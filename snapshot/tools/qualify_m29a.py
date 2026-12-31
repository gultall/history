#!/usr/bin/env python3
"""Exercise M29a with two disposable NVMe disks and a USB system image."""

import boot_configuration
import argparse
import hashlib
from pathlib import Path
import re
import shutil
import subprocess

import disk_layout
import gultall
from flash_gultall import OFFSET
from qualify_m11c import Guest
from qualify_m12c import has_console_text, label_pixels
from qualify_m13a import type_text
from qualify_m25b import backend
from qualify_m26 import arm_flush_error, once_flush_error
from qualify_m27_usb_root import PROMPT, command, require_power_event

FIRST = "/dev/nvme0"
SECOND = "/dev/nvme1"
VERSION = "Milestone 29a"


def create_fixture(path, mib):
    with path.open("xb") as stream:
        stream.truncate(mib * 1024 * 1024)
    subprocess.run(["sgdisk", "--new=1:2048:+16M", "--typecode=1:8300", path], check=True)
    with path.open("r+b") as stream:
        stream.seek(2064 * 512)
        stream.write(b"existing content must survive preview")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def boot(output, name, image, disks, accel, *, stall_first=False, first_blkdebug=None):
    options = [
        "-no-shutdown", "-cpu", "qemu64,+nx,+fxsr,+sse,+sse2,+rdrand",
        "-device", "pcie-root-port,id=storage-port,port=1,chassis=1,addr=c.0",
    ]
    for index, disk in enumerate(disks):
        path = str(disk).replace(",", ",,")
        driver = f"file={path}"
        if stall_first and index == 0:
            driver = f"file.driver=blkdebug,file.image.driver=file,file.image.filename={path}"
        elif first_blkdebug is not None and index == 0:
            config = str(first_blkdebug).replace(",", ",,")
            driver = (f"file.driver=blkdebug,file.align=512,file.config={config},"
                      f"file.image.driver=file,file.image.filename={path}")
        slot = "addr=b.0,mqes=2047" if index == 0 else "bus=storage-port,addr=0,mqes=7"
        options += [
            "-drive", f"if=none,id=disk{index},format=raw,cache=writeback,{driver}",
            "-device", f"nvme,drive=disk{index},serial=PG29-{index},{slot}",
        ]
    return Guest(4, name, root=output, system_image=image, ram=1024, accel=accel,
                 debug_exit=False, text_profile=True, system_usb=True,
                 allow_reboot=True, extra_options=options)


def ready(guest, boots=1, prompts=1):
    guest.wait("USB: device-scoped VT-d block device ready", count=boots)
    guest.wait("NVMe 005800: namespace 1 ready", count=boots)
    guest.wait("NVMe 010000: namespace 1 ready", count=boots)
    guest.wait(PROMPT, count=prompts)
    assert guest.text().count(f"OS VERSION: {VERSION}") >= boots


def dialog(guest, line, confirm, *, edit=False):
    before = guest.text()
    type_text(guest, line + "\n")
    if edit:
        menu = "[P] Use whole disk"
        guest.wait(menu, count=before.count(menu) + 1)
        type_text(guest, "p")
        guest.wait("Proposed GPT", count=before.count("Proposed GPT") + 1)
        type_text(guest, "w")
    prompt = "Proceed? [No]"
    guest.wait(prompt, count=before.count(prompt) + 1)
    type_text(guest, "y" if confirm else "\n")
    guest.wait(PROMPT, count=before.count(PROMPT) + 1)
    return guest.text()[len(before):]


def alias_for(listing, disk):
    match = re.search(rf"^{re.escape(disk)} .*\n  alias (/dev/nvme-id-[0-9a-f]+)",
                      listing, re.MULTILINE)
    assert match, listing
    return match[1]


def mount(guest, partition, name):
    result = command(guest, f"disk mount {partition} /mnt/{name}")
    assert f"Mounted /mnt/{name}" in result, result


def prepare_disk(guest, disk, name, alias=None):
    result = dialog(guest, f"disk edit {alias or disk}", True, edit=True)
    assert "GPT written and partition devices refreshed." in result, result
    part = disk + "p1"
    entries = command(guest, "ls /dev")
    assert part.removeprefix("/dev/") in entries, entries
    result = dialog(guest, f"format -T ext4 {part}", True)
    assert "ext4 created and flushed." in result, result
    mount(guest, part, name)
    return part


def unmount(guest, partition):
    result = command(guest, f"disk unmount {partition}")
    assert f"Unmounted {partition}" in result, result


def mount_lifecycle(guest, partition, other_partition, disk):
    unmount(guest, partition)
    command(guest, "mkdir /home/root/occupied")
    command(guest, "write /home/root/occupied/saved existing-contents")
    request = f"disk mount {partition} /home/root/occupied"
    result = dialog(guest, request, False)
    assert "will hide the directory's contents" in result and "Mount canceled." in result, result
    assert "existing-contents" in command(guest, "cat /home/root/occupied/saved")
    result = dialog(guest, request, True)
    assert "Mounted /home/root/occupied" in result, result
    assert "mounted at /data/home/root/occupied" in command(guest, "disk list")
    assert "error -2" in command(guest, "cat /home/root/occupied/saved")
    command(guest, "write /home/root/occupied/mounted-data on-partition")
    prompt = "gultall:/data/home/root/occupied $ "
    command(guest, "cd /home/root/occupied", prompt)
    result = command(guest, f"disk unmount {partition}", prompt)
    assert "Volume is busy." in result, result
    command(guest, "cd /")
    unmount(guest, partition)
    assert "existing-contents" in command(guest, "cat /home/root/occupied/saved")
    result = command(guest, f"disk mount {partition} /home/root/new-cover")
    assert "Mounted /home/root/new-cover" in result, result
    assert "on-partition" in command(guest, "cat /home/root/new-cover/mounted-data")
    unmount(guest, other_partition)
    response = command(guest, f"disk mount {other_partition} /home/root/new-cover/nested")
    assert "Mounted /home/root/new-cover/nested" in response, response
    result = command(guest, f"disk unmount {partition}")
    assert "Volume is busy." in result, result
    unmount(guest, other_partition)
    mount(guest, other_partition, "second")
    arm_flush_error(guest, disk, "disk0")
    result = command(guest, f"disk unmount {partition}")
    assert "error -5" in result, result
    assert "on-partition" in command(guest, "cat /home/root/new-cover/mounted-data")
    unmount(guest, partition)
    assert "directory" in command(guest, "stat /home/root/new-cover")
    for path in ("/", "/dev", "/data", "/bin", "/mnt/host"):
        result = command(guest, f"disk mount {partition} {path}")
        assert "error -16" in result, result
    mount(guest, partition, "first")
    print("General mount paths, confirmation, busy unmount and flush failure recovery PASS", flush=True)


def check_media(path, output, name, expected):
    result = subprocess.run(["sgdisk", "--verify", path], check=True, capture_output=True, text=True)
    assert "No problems found" in result.stdout, result.stdout
    with path.open("rb") as source:
        layout = disk_layout.read_layout(source)
    part, = layout.parts
    assert part.kind == disk_layout.LINUX and part.first == 2048
    assert part.last == path.stat().st_size // disk_layout.SECTOR - disk_layout.TABLE_SECTORS - 2
    extracted = output / f"{name}.ext4"
    disk_layout.extract_partition(path, part, extracted)
    result = subprocess.run(["e2fsck", "-fn", extracted], capture_output=True, text=True)
    assert result.returncode == 0, result.stdout + result.stderr
    data = subprocess.check_output(["debugfs", "-R", "cat /saved", extracted],
                                   stderr=subprocess.DEVNULL)
    assert data == expected


def timeout_case(output, image, disks, surviving_part, accel):
    guest = boot(output, "nvme-timeout", image, disks, accel, stall_first=True)
    try:
        ready(guest)

        def monitor(line):
            assert guest.qmp("human-monitor-command", {"command-line": line}) == ""

        monitor('qemu-io disk0 "break read_aio nvme-held"')
        failed = command(guest, f"disk rescan {FIRST}")
        assert "NVMe 005800: lost completion, DMA isolation Ok(())" in failed, failed
        listing = command(guest, "disk list")
        assert "Partition map unavailable" in listing and "PG29-1" in listing, listing
        assert "Suspended request 'nvme-held'" in (guest.directory / "stderr.log").read_text()
        monitor('qemu-io disk0 "resume nvme-held"')
        mount(guest, surviving_part, "second")
        assert "persisted-second" in command(guest, "cat /mnt/second/saved")
        assert "usb-with-nvme" in command(guest, "cat /data/usb-note")
    finally:
        guest.close()
    print(f"{accel}: outstanding NVMe read timeout, late release and surviving devices PASS",
          flush=True)


def check_unavailable_share(guest):
    assert "virtio-fs: mounted /mnt/host" not in guest.text()
    result = command(guest, "stat /mnt/host")
    assert "/mnt/host: directory" in result, result
    result = command(guest, "write /mnt/host/check no-host-export")
    assert "error -30" in result, result
    result = command(guest, "cat /mnt/host/check")
    assert "error -2" in result, result
    result = command(guest, "mkdir /mnt/host/child")
    assert "error -30" in result, result
    result = command(guest, "rmdir /mnt/host")
    assert "error -16" in result, result


def virtio_case(production, output, accel, virtiofsd):
    image = output / "virtio-system.img"
    spare = output / "virtio-spare.img"
    shutil.copyfile(production, image)
    create_fixture(spare, 32)
    def boot_virtio(name, **share_options):
        return Guest(4, name, root=output, system_image=image, ram=1024, accel=accel,
                     debug_exit=False, text_profile=True,
                     extra_options=[
                         "-drive", f"if=none,id=spare,format=raw,file={spare}",
                         "-device", "virtio-blk-pci,disable-legacy=on,drive=spare,addr=08.0",
                     ], **share_options)

    guest = boot_virtio("virtio")
    try:
        guest.wait("BOOT: starting /bin/init from system root")
        guest.wait(PROMPT)
        listing = command(guest, "disk list")
        disks = re.findall(r"^/dev/vd[0-9]+  Virtio block", listing, re.MULTILINE)
        assert len(disks) == 2, listing
        assert "mounted at /\n" in listing and "mounted at /data\n" in listing, listing
        entries = command(guest, "ls /dev")
        for disk in disks:
            assert disk.split()[0].removeprefix("/dev/") + "p1" in entries, entries
        check_unavailable_share(guest)
        command(guest, "write /data/virtio-note virtio-data")
        assert "virtio-data" in command(guest, "cat /data/virtio-note")
    finally:
        guest.close()
    print(f"{accel}: virtio boot and spare disk nodes share the block registry PASS",
          flush=True)

    if virtiofsd is None:
        return

    export = output / "export"
    export.mkdir()
    (export / "seed").write_bytes(b"host-seeded")
    with backend(virtiofsd, export, output / "virtiofsd.log") as (_, socket):
        guest = boot_virtio("virtio-share", host_share_socket=socket)
        try:
            guest.wait(PROMPT)
            assert "virtio-fs: mounted /mnt/host" in guest.text()
            assert "ext4: mounted system root read-only" in guest.text()
            result = command(guest, "cat /mnt/host/seed")
            assert "host-seeded" in result, result
            command(guest, "write /mnt/host/check guest-export")
            assert (export / "check").read_bytes() == b"guest-export"
        finally:
            guest.close()
    with backend(virtiofsd, export, output / "virtiofsd-wrong-tag.log") as (_, socket):
        guest = boot_virtio("virtio-wrong-tag", host_share_socket=socket, share_tag="wrong-tag")
        try:
            guest.wait(PROMPT)
            check_unavailable_share(guest)
        finally:
            guest.close()
    print(f"{accel}: active export and wrong-tag read-only fallback with a spare disk PASS",
          flush=True)


def exercise(production, output, accel, *, control_probe=False, virtiofsd=None):
    output.mkdir(parents=True, exist_ok=False)
    image = output / "usb.img"
    shutil.copyfile(production, image)
    config = output / "limine.conf"
    esp = f"{image}@@{OFFSET}"
    boot_configuration.extract_text(esp, config)
    config.write_text(gultall.set_limine_timeout(config.read_text(), 0))
    boot_configuration.store_text(esp, config)
    disks = [output / "first.img", output / "second.img"]
    create_fixture(disks[0], 64)
    create_fixture(disks[1], 192)
    before = [digest(path) for path in disks]
    flush_fault = output / "unmount-flush.conf"
    once_flush_error(flush_fault)
    guest = boot(output, "initial", image, disks, accel, first_blkdebug=flush_fault)
    try:
        guest.wait(f"SPLASH ready: {VERSION}")
        label_pixels(guest.capture("splash-version"), VERSION, 181)
        ready(guest)
        listing = command(guest, "disk list")
        assert "/dev/usb0" in listing and "PG29-0" in listing and "PG29-1" in listing, listing
        assert "mounted at /" in listing and "mounted at /data" in listing, listing
        alias = alias_for(listing, FIRST)
        entries = command(guest, "ls /dev")
        assert "nvme0p1" in entries and "usb0p2" in entries and alias.split("/")[-1] in entries
        check_unavailable_share(guest)
        result = dialog(guest, f"disk edit {alias}", False, edit=True)
        assert "No changes written." in result, result
        result = dialog(guest, f"format -T ext4 {FIRST}p1", False)
        assert "No changes written." in result, result
        if control_probe:
            result = command(guest, "/tests/block_control_probe")
            assert "M29a block handle rights and stale revisions PASS" in result, result
        assert [digest(path) for path in disks] == before
        print(f"{accel}: /dev devices and aliases, boot mount paths, default-No preservation", flush=True)
        assert "error -16" in command(guest, "disk edit /dev/usb0")
        assert "error -16" in command(guest, "format -T ext4 /dev/usb0p2")
        assert "Partition devices refreshed." in command(guest, f"disk rescan {FIRST}")
        partitions = [
            prepare_disk(guest, FIRST, "first", alias),
            prepare_disk(guest, SECOND, "second"),
        ]
        mount_lifecycle(guest, *partitions, disks[0])
        assert "error -16" in command(guest, f"disk edit {FIRST}")
        assert "error -16" in command(guest, f"format -T ext4 {partitions[0]}")
        for name in ("first", "second"):
            command(guest, f"write /mnt/{name}/saved persisted-{name}")
            assert f"persisted-{name}" in command(guest, f"cat /mnt/{name}/saved")
        command(guest, "write /data/usb-note usb-with-nvme")
        prompts = guest.text().count(PROMPT)
        type_text(guest, "reboot\n")
        ready(guest, boots=2, prompts=prompts + 1)
        require_power_event(guest, ("RESET", "guest-reset"), "running")
        assert alias_for(command(guest, "disk list"), FIRST) == alias
        for partition, name in zip(partitions, ("first", "second")):
            mount(guest, partition, name)
            assert f"persisted-{name}" in command(guest, f"cat /mnt/{name}/saved")
        assert "usb-with-nvme" in command(guest, "cat /data/usb-note")
        type_text(guest, "shutdown")
        guest.key("ret", True, delay=0)
        require_power_event(guest, ("SHUTDOWN", "guest-shutdown"), "shutdown")
        assert guest.text().count("orderly shutdown complete") == 4
        print(f"{accel}: mounted-device protection, dual mounts, USB data, reboot and shutdown", flush=True)
    finally:
        guest.close()

    for path, name in zip(disks, ("first", "second")):
        check_media(path, output, name, f"persisted-{name}".encode())
    guest = boot(output, "after-power-off", image, disks, accel)
    try:
        ready(guest)
        assert alias_for(command(guest, "disk list"), FIRST) == alias
        for partition, name in zip(partitions, ("first", "second")):
            mount(guest, partition, name)
            assert f"persisted-{name}" in command(guest, f"cat /mnt/{name}/saved")
        assert "usb-with-nvme" in command(guest, "cat /data/usb-note")
        result = command(guest, "cat /etc/version.jsonc")
        assert VERSION in result, result
        assert has_console_text(guest.capture("version"), VERSION)
    finally:
        guest.close()
    print(f"{accel}: both GPT copies, e2fsck, file persistence and displayed version PASS", flush=True)
    timeout_case(output, image, disks, partitions[1], accel)
    virtio_case(production, output, accel, virtiofsd)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, default=gultall.BUILD / "m29a")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    parser.add_argument("--control-probe", action="store_true",
                        help="require /tests/block_control_probe in the source image")
    parser.add_argument("--virtiofsd", type=Path,
                        help="also qualify the host export with this virtiofsd executable")
    args = parser.parse_args()
    exercise(args.image.resolve(), args.output.resolve(), args.accel,
             control_probe=args.control_probe, virtiofsd=args.virtiofsd)
