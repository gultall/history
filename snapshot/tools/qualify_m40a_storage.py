#!/usr/bin/env python3
"""Check the Trash directory created by image packaging and the native formatter."""

import argparse
from pathlib import Path
import shutil
import subprocess
from uuid import uuid4

import disk_layout
from qualify_m27_usb_root import PROMPT, command
from qualify_m29a import boot, dialog, mount, unmount


def check_directory(volume):
    subprocess.run(["e2fsck", "-fn", volume], check=True)
    status = subprocess.check_output(["debugfs", "-R", "stat /.trash", volume], text=True)
    assert "Type: directory" in status and "Mode:  01777" in status, status
    acl = subprocess.check_output(["debugfs", "-R", "ea_list /.trash", volume], text=True)
    assert "trusted.gultall.acl (32)" in acl, acl


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    usb = output / "live.img"
    shutil.copyfile(args.image, usb)
    with usb.open("rb") as file:
        system = disk_layout.read_layout(file)
    for index, partition in enumerate(system.parts[1:], start=1):
        check_directory(disk_layout.extract_partition(usb, partition, output / f"live-{index}.ext4"))

    disk = output / "target.img"
    blank = output / "blank.img"
    with blank.open("xb") as file:
        file.truncate(16 << 20)
    disk_layout.create_image(disk, uuid4(), [(disk_layout.LINUX, uuid4(), "Format test", blank)])
    device = "/dev/nvme0p1"
    with boot(output, "format", usb, (disk,), args.accel) as guest:
        guest.wait("SPLASH ready: Milestone 40a")
        guest.wait(PROMPT)
        assert "0.40.1" in command(guest, "cat /sys/summary")
        assert "0.40.1" in command(guest, "fetch")
        result = dialog(guest, f"format -T ext4 {device}", True)
        assert "ext4 created and flushed." in result, result
        mount(guest, device, "trash-test")
        trash = "/mnt/trash-test/.trash"
        assert "directory" in command(guest, f"stat {trash}")
        denied = command(guest, f"mkdir {trash}/check")
        assert "error -13" in denied, denied
        unmount(guest, device)

    with disk.open("rb") as file:
        layout = disk_layout.read_layout(file)
    check_directory(disk_layout.extract_partition(disk, layout.parts[0], output / "target.ext4"))
    print(f"{args.accel}: live and native Trash directories, unscoped denial, and release 0.40.1")


if __name__ == "__main__":
    main()
