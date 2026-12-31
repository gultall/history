#!/usr/bin/env python3
"""Boot the same VirtIO disk on Q35 and i440FX and verify DMA admission."""

import argparse
from pathlib import Path
import shutil
import time

from qualify_m11c import Guest
from qualify_m19b import type_text
from qualify_m25b import backend, wait_for
from qualify_m27_usb_root import require_power_event
from qualify_m37a_administrator import command, wait_file
from qualify_m45e_battery import terminal


def boot(disk, output, name, machine, accel, *, platform_dma=False, share_socket=None):
    def configure(args):
        index = args.index("-machine") + 1
        config = args[index].split(",", 1)[1]
        args[index] = f"{machine},{config}"
        if platform_dma:
            index = next(i for i, arg in enumerate(args)
                         if arg.startswith("virtio-blk-pci,disable-legacy=on,drive=system,"))
            args[index] += ",iommu_platform=on"

    return Guest(2, name, root=output, system_image=disk, ram=1024, accel=accel,
                 graphics=True, graphics_size=(800, 600), debug_exit=False,
                 host_share_socket=share_socket,
                 extra_options=("-nic", "none", "-no-shutdown"),
                 command_transform=configure)


def shutdown(guest):
    type_text(guest, "shutdown")
    guest.key("ret", True, display=1, delay=0)
    guest.wait("power: services retired and native storage flushed")
    require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")


def exercise(image, output, machine, accel):
    output.mkdir()
    disk = output / "disk.img"
    shutil.copyfile(image, disk)
    marker = b"virtio-persisted"
    with boot(disk, output, "first", machine, accel) as guest:
        terminal(guest)
        command(guest, "write ~/virtio-marker virtio-persisted")
        wait_file(guest, disk, output, "/home/user/virtio-marker", marker, timeout=45)
        shutdown(guest)
    with boot(disk, output, "reboot", machine, accel) as guest:
        terminal(guest)
        command(guest, "cat ~/virtio-marker > ~/virtio-after-reboot")
        wait_file(guest, disk, output, "/home/user/virtio-after-reboot", marker, timeout=45)
        shutdown(guest)
    print(f"{accel} {machine}: boot, input, display, persistent block I/O and S5 passed", flush=True)


def deny_platform_dma(image, output, accel):
    output.mkdir()
    disk = output / "disk.img"
    shutil.copyfile(image, disk)
    with boot(disk, output, "guest", "pc", accel, platform_dma=True) as guest:
        deadline = time.monotonic() + 45
        while "system root mount failed" not in guest.text() and time.monotonic() < deadline:
            time.sleep(.05)
        log = guest.text()
        assert "system root mount failed" in log, log[-2500:]
        assert "guest-physical DMA requires VERSION_1 without ACCESS_PLATFORM" in log
        assert "BLOCK PCI 003800 omitted: Unsupported" in log
        assert "init: desktop ready" not in log
    print(f"{accel} i440FX: VirtIO disk requiring platform DMA was refused", flush=True)


def exercise_share(image, output, accel, virtiofsd):
    output.mkdir()
    export = output / "export"
    export.mkdir()
    (export / "host.txt").write_text("from-host")
    disk = output / "disk.img"
    shutil.copyfile(image, disk)
    with backend(virtiofsd, export, output / "virtiofsd.log") as (_, socket):
        with boot(disk, output, "guest", "pc", accel, share_socket=socket) as guest:
            terminal(guest)
            guest.wait("virtio-fs: mounted /mnt/host")
            command(guest, "cat /mnt/host/host.txt > ~/virtiofs-read && write /mnt/host/guest.txt from-guest")
            wait_file(guest, disk, output, "/home/user/virtiofs-read", b"from-host", timeout=40)
            path = export / "guest.txt"
            wait_for(lambda: path.exists() and path.read_bytes() == b"from-guest", "guest write")
    print(f"{accel} i440FX: VirtIO filesystem reads and writes passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--virtiofsd", help="also verify a real filesystem share on i440FX")
    args = parser.parse_args()
    image = args.image.resolve()
    output = args.output.resolve()
    output.mkdir(parents=True)
    exercise(image, output / "i440fx", "pc", args.accel)
    exercise(image, output / "q35", "q35", args.accel)
    deny_platform_dma(image, output / "platform-dma", args.accel)
    if args.virtiofsd:
        exercise_share(image, output / "i440fx-share", args.accel, args.virtiofsd)
