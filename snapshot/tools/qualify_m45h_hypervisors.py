#!/usr/bin/env python3
"""Boot the same production image on four emulated hardware profiles."""

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import struct
import subprocess
import time
from uuid import uuid4

from qualify_m11c import Guest
from qualify_m19b import type_text
from qualify_m27_usb_root import require_power_event
from qualify_m32a_accounts import read
from qualify_m32a_power import expect_reset
from qualify_m37a_administrator import command, wait_file
from qualify_m45e_battery import terminal
from qualify_m45g_nvme_stall import run, wait_for

DESKTOP_READY = "init: desktop ready"


def qemu(image, output, board, accel):
    output.mkdir()
    disk = output / "release.img"
    shutil.copyfile(image, disk)

    def configure(args):
        args[args.index("-machine") + 1] = f"{board},i8042=off"

    with Guest(2, "guest", root=output, system_image=disk, ram=1024, accel=accel,
               graphics=True, graphics_size=(800, 600), debug_exit=False, allow_reboot=True,
               extra_options=("-nic", "none", "-no-shutdown"), command_transform=configure) as guest:
        guest.wait(DESKTOP_READY, timeout=75)
        assert "ACPI runtime namespace ready" in guest.text()
        assert "OS VERSION: Milestone 45h" in guest.text()
        guest.capture("desktop", display=1)
        terminal(guest)
        if board == "q35":
            type_text(guest, "reboot")
            guest.key("ret", True, display=1, delay=0)
            expect_reset(guest, DESKTOP_READY, 2)
            terminal(guest)
        type_text(guest, "shutdown")
        guest.key("ret", True, display=1, delay=0)
        guest.wait("power: services retired and native storage flushed")
        require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
    reset = ", reset" if board == "q35" else ""
    print(f"QEMU {board} ({accel}): ACPI initialization, desktop boot{reset}, and S5 passed", flush=True)


def configure_x2apic(args):
    args[args.index("-machine") + 1] += ",kernel-irqchip=split"
    args[args.index("-cpu") + 1] += ",+x2apic"
    # Leave a gap in the APIC ID space and put the second enabled CPU at ID 256.
    args[args.index("-smp") + 1] = "cpus=1,sockets=8,cores=64,threads=1,maxcpus=512"
    args += ["-device", "intel-iommu,intremap=on,eim=on",
             "-device", "qemu64-x86_64-cpu,socket-id=4,core-id=0,thread-id=0"]


def configure_pcie(args):
    disk = next(index for index, arg in enumerate(args)
                if arg.startswith("virtio-blk-pci,disable-legacy=on,drive=system,"))
    args[disk - 1:disk + 1] = [
        "-device", "pxb-pcie,id=extra,bus=pcie.0,addr=1c.0,bus_nr=64",
        "-device", "pcie-root-port,id=disk-port,bus=extra,addr=1.0",
        "-device", "virtio-blk-pci,disable-legacy=on,drive=system,bus=disk-port,addr=0.0,bootindex=1",
    ]
    for index, arg in enumerate(args):
        if arg.startswith(("VGA,id=", "virtio-keyboard-pci", "virtio-gpu-pci", "virtio-mouse-pci")):
            args[index] += ",bus=pcie.0"


def qemu_discovery(image, output, scenario):
    output.mkdir()
    disk = output / "release.img"
    shutil.copyfile(image, disk)
    configure = configure_x2apic if scenario == "x2apic" else configure_pcie
    with Guest(2, "guest", root=output, system_image=disk, ram=1024, accel="kvm",
               graphics=True, graphics_size=(800, 600), debug_exit=False,
               extra_options=("-nic", "none"), command_transform=configure) as guest:
        if scenario == "x2apic":
            cpus = guest.qmp("query-cpus-fast")
            assert {cpu["cpu-index"] for cpu in cpus} == {0, 256}, cpus
            guest.wait("CPU_INVENTORY discovered=2 bsp=0 mode=x2apic", timeout=75)
            guest.wait("BOOT SMP: all 2 processors online", timeout=75)
        else:
            guest.wait("ext4: mounted system root read-only", timeout=75)
            assert "PCI: ECAM segment 0000" in guest.text()
        guest.wait(DESKTOP_READY, timeout=75)
        guest.capture("desktop", display=1)
        if scenario == "x2apic":
            terminal(guest)
            command(guest, "cat /sys/cpu/summary > ~/cpu-summary && cat /sys/cpu/core256 > ~/cpu-core"
                    " && write ~/cpu-verified yes")
            snapshot = wait_file(guest, disk, output, "/home/user/cpu-verified", b"yes")
            summary = json.loads(read(snapshot, "/home/user/cpu-summary"))
            core = json.loads(read(snapshot, "/home/user/cpu-core"))
            assert summary["online_cpus"] == summary["physical_cores"] == 2, summary
            assert core["core_id"] == 256, core
            assert [cpu["apic_id"] for cpu in core["logical_cpus"]] == [256], core
    print(f"QEMU Q35 (KVM) {scenario}: desktop boot passed", flush=True)


def _free_port():
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def _rfb_connect(port):
    sock = socket.create_connection(("127.0.0.1", port), timeout=15)
    stream = sock.makefile("rb", buffering=0)

    def recv(n):
        chunks = []
        while n:
            part = stream.read(n)
            if not part:
                raise EOFError("RFB connection closed")
            chunks.append(part)
            n -= len(part)
        return b"".join(chunks)

    version = recv(12)
    sock.sendall(version)
    if version >= b"RFB 003.007\n":
        methods = recv(recv(1)[0])
        assert 1 in methods, methods
        sock.sendall(b"\x01")
        if version >= b"RFB 003.008\n":
            assert recv(4) == bytes(4)
    else:
        assert recv(4) == b"\x00\x00\x00\x01"
    sock.sendall(b"\x01")
    recv(4)
    recv(16)
    recv(struct.unpack("!I", recv(4))[0])
    return sock


def _rfb_tap(sock, sym):
    sock.sendall(struct.pack("!BBHI", 4, 1, 0, sym))
    time.sleep(0.05)
    sock.sendall(struct.pack("!BBHI", 4, 0, 0, sym))
    time.sleep(0.05)


def _rfb_word(sock, text):
    for ch in text:
        _rfb_tap(sock, ord(ch))


@contextmanager
def _virtualbox(directory, release, probe):
    env = {**os.environ, "VBOX_USER_HOME": str(directory / "config")}
    name = f"M45h-hv-{uuid4().hex[:8]}"
    disk = directory / "release.vdi"
    run("qemu-img", "convert", "-f", "raw", "-O", "vdi", release, disk)

    def vbox(*args):
        return run("VBoxManage", *args, env=env, timeout=45)

    vbox("createvm", "--name", name, "--basefolder", directory, "--ostype", "Other_64",
         "--register")
    try:
        vbox("modifyvm", name, "--chipset", "ich9", "--firmware", "efi",
             "--memory", "1024", "--cpus", "2", "--graphicscontroller", "vmsvga",
             "--paravirtprovider", "minimal", "--ioapic", "on",
             "--nic1", "none", "--uart1", "0x3f8", "4", "--uartmode1", "file",
             directory / "serial.log")
        for controller, image, bootable in (("Release", disk, "on"), ("Scratch", probe, "off")):
            vbox("storagectl", name, "--name", controller, "--add", "pcie", "--controller",
                 "NVMe", "--portcount", "1", "--hostiocache", "on", "--bootable", bootable)
            vbox("storageattach", name, "--storagectl", controller, "--port", "0", "--device",
                 "0", "--type", "hdd", "--medium", image)
        vbox("startvm", name, "--type", "headless")
        yield (name, env)
    finally:
        subprocess.run(["VBoxManage", "controlvm", name, "poweroff"], env=env,
                       timeout=30, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(["VBoxManage", "unregistervm", name], env=env,
                       timeout=30, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


@contextmanager
def _vmware(directory, release, probe):
    disk = directory / "release.vmdk"
    run("qemu-img", "convert", "-f", "raw", "-O", "vmdk", release, disk)
    vnc_port = _free_port()
    config = directory / "gultall.vmx"
    settings = {
        ".encoding": "UTF-8", "config.version": "8", "virtualHW.version": "21",
        "displayName": "Gultall M45h", "guestOS": "other-64", "firmware": "efi",
        "uefi.secureBoot.enabled": "FALSE", "numvcpus": "2", "memsize": "1024",
        "floppy0.present": "FALSE", "usb.present": "FALSE", "sound.present": "FALSE",
        "ethernet0.present": "FALSE", "mks.enable3d": "FALSE",
        "nvme0.present": "TRUE", "nvme0:0.present": "TRUE", "nvme0:0.fileName": disk.name,
        "nvme1.present": "TRUE", "nvme1:0.present": "TRUE", "nvme1:0.fileName": probe.name,
        "nvme0.pciSlotNumber": "224", "nvme1.pciSlotNumber": "256",
        "serial0.present": "TRUE", "serial0.fileType": "file",
        "serial0.fileName": "serial.log", "serial0.startConnected": "TRUE",
        "pciBridge0.present": "TRUE", "pciBridge0.pciSlotNumber": "17",
        "RemoteDisplay.vnc.enabled": "TRUE",
        "RemoteDisplay.vnc.ip": "127.0.0.1",
        "RemoteDisplay.vnc.port": str(vnc_port),
    }
    for bridge in range(4, 8):
        settings.update({
            f"pciBridge{bridge}.present": "TRUE", f"pciBridge{bridge}.virtualDev": "pcieRootPort",
            f"pciBridge{bridge}.functions": "8", f"pciBridge{bridge}.pciSlotNumber": str(17 + bridge),
        })
    config.write_text("".join(f'{key} = "{value}"\n' for key, value in settings.items()))
    try:
        run("vmrun", "-T", "ws", "start", config, "nogui", timeout=45)
        yield (config, vnc_port)
    finally:
        subprocess.run(["vmrun", "-T", "ws", "stop", config, "hard"], timeout=30,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def emulated_nvme(image, output, name, platform):
    output.mkdir()
    scratch = output / "scratch.vmdk"
    run("qemu-img", "create", "-f", "vmdk", scratch, "64M")
    log = output / "serial.log"

    def log_text():
        return log.read_text(errors="replace") if log.is_file() else ""

    def has_text(needle):
        text = log_text()
        if "FATAL" in text:
            raise RuntimeError(f"Guest panicked. See {log}.")
        return needle in text

    launcher = _virtualbox if platform == "virtualbox" else _vmware
    with launcher(output, image, scratch) as handle:
        wait_for(lambda: has_text(DESKTOP_READY) and has_text("login-actions.jsonc: exited"),
                 f"{name} desktop in {log}", seconds=120)
        text = log_text()
        assert "ACPI runtime namespace ready" in text
        assert "OS VERSION: Milestone 45h" in text
        assert "namespace 1 ready" in text
        assert "ACPI power: S5=true" in text
        time.sleep(1.0)
        if platform == "virtualbox":
            vm_name, env = handle
            for _ in range(3):
                run("VBoxManage", "controlvm", vm_name, "keyboardputscancode", "e0", "5b", "e0", "db", env=env)
                time.sleep(0.6)
                run("VBoxManage", "controlvm", vm_name, "keyboardputstring", "terminal", env=env)
                time.sleep(0.5)
                run("VBoxManage", "controlvm", vm_name, "keyboardputscancode", "1c", "9c", env=env)
                try:
                    wait_for(lambda: has_text("seat 2"), f"{name} Terminal in {log}", seconds=15)
                    break
                except TimeoutError:
                    continue
            assert has_text("seat 2"), f"{name} did not open Terminal: {log}"
            time.sleep(0.5)
            run("VBoxManage", "controlvm", vm_name, "keyboardputstring", "shutdown", env=env)
            time.sleep(0.3)
            run("VBoxManage", "controlvm", vm_name, "keyboardputscancode", "1c", "9c", env=env)
            wait_for(lambda: has_text("power: services retired and native storage flushed"),
                     f"{name} shutdown flush in {log}", seconds=45)
            def vbox_powered_off():
                res = subprocess.run(
                    ["VBoxManage", "showvminfo", vm_name, "--machinereadable"],
                    env=env, capture_output=True, text=True, timeout=15,
                )
                return res.returncode == 0 and 'VMState="poweroff"' in res.stdout

            wait_for(vbox_powered_off, f"{name} guest S5 poweroff", seconds=45)
        else:
            config, vnc_port = handle
            sock = _rfb_connect(vnc_port)
            try:
                for _ in range(3):
                    _rfb_tap(sock, 0xFFEB)  # Super_L
                    time.sleep(0.6)
                    _rfb_word(sock, "terminal")
                    time.sleep(0.5)
                    _rfb_tap(sock, 0xFF0D)  # Return
                    try:
                        wait_for(lambda: has_text("seat 2"), f"{name} Terminal in {log}", seconds=15)
                        break
                    except TimeoutError:
                        continue
                assert has_text("seat 2"), f"{name} did not open Terminal: {log}"
                time.sleep(0.5)
                _rfb_word(sock, "shutdown")
                time.sleep(0.3)
                _rfb_tap(sock, 0xFF0D)
            finally:
                sock.close()
            wait_for(lambda: has_text("power: services retired and native storage flushed")
                     and has_text("power: firmware prepared S5"),
                     f"{name} shutdown S5 in {log}", seconds=45)
            wait_for(
                lambda: str(config) not in subprocess.check_output(
                    ["vmrun", "-T", "ws", "list"], text=True, timeout=15),
                f"{name} guest S5 poweroff", seconds=45,
            )
        final_text = log_text()
        assert "S5 AML access failed" not in final_text, final_text[-1500:]
        assert "Power transition firmware preparation failed" not in final_text, final_text[-1500:]
    print(f"{name}: ACPI initialized, native NVMe registered, desktop booted, and guest S5 passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--platform", action="append",
                        choices=("q35", "i440fx", "virtualbox", "vmware", "x2apic", "pcie"))
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    image = args.image.resolve(strict=True)
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    with image.open("rb") as stream:
        fingerprint = hashlib.file_digest(stream, "sha256").hexdigest()
    print(f"Image SHA-256 {fingerprint}", flush=True)
    # Keep generated files and any VM-local configuration away from existing guests.
    for platform in args.platform or ("q35", "i440fx", "virtualbox", "vmware"):
        if platform == "virtualbox":
            emulated_nvme(image, output / platform, "VirtualBox", "virtualbox")
        elif platform == "vmware":
            emulated_nvme(image, output / platform, "VMware Workstation", "vmware")
        elif platform in ("x2apic", "pcie"):
            qemu_discovery(image, output / platform, platform)
        else:
            qemu(image, output / platform, "q35" if platform == "q35" else "pc", args.accel)
    with image.open("rb") as stream:
        assert hashlib.file_digest(stream, "sha256").hexdigest() == fingerprint
