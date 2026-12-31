#!/usr/bin/env python3
"""Exercise native USB Attached SCSI and Bulk-Only with disposable QEMU disks."""

import argparse
from pathlib import Path
import re
import shutil
import subprocess
from time import sleep
from uuid import UUID, uuid4

import disk_layout
from qualify_m12c import label_pixels

from qualify_m13a import type_text
from qualify_m27_usb_root import PROMPT, command
from qualify_m29a import boot
from qualify_m29c import expect
from qualify_m30a import layout
from qualify_m34a import replace_partition
from qualify_m45a_hotplug import insert, media
from qualify_m45a_recovery_mount import installed_recovery


def attach_uas(guest, image):
    guest.qmp("blockdev-add", {
        "node-name": "uas-media", "driver": "raw",
        "file": {"driver": "file", "filename": str(image)},
    })
    guest.qmp("device_add", {"driver": "usb-uas", "bus": "xhci.0", "port": "3",
                            "id": "uas-target", "attached": False})
    guest.qmp("device_add", {"driver": "scsi-hd", "drive": "uas-media",
                            "bus": "uas-target.0", "lun": 0, "id": "uas-disk"})
    set_attached(guest, True)


def set_attached(guest, attached):
    guest.qmp("qom-set", {"path": "/machine/peripheral/uas-target",
                          "property": "attached", "value": attached})


def wait_partition(guest, before):
    guest.wait("USB: published removable disk usb", count=before.count(
        "USB: published removable disk usb") + 1)
    match = re.search(r"USB: published removable disk (usb\d+)", guest.text()[len(before):])
    assert match, guest.text()[len(before):]
    return f"/dev/{match[1]}p1"


def qualify(image, output, accel):
    output.mkdir(parents=True)
    system = installed_recovery(image, output)
    uas = media(output, "uas")
    bot = media(output, "bot")
    with boot(output, "guest", system, (), accel) as guest:
        guest.wait("init: starting console recovery shell")
        guest.wait(PROMPT)
        guest.wait("OS VERSION: Milestone 45d")
        before = guest.text()
        attach_uas(guest, uas)
        guest.wait("UAS transport")
        partition = wait_partition(guest, before)
        expect(guest, "lsusb", "[UAS]", "[Bulk-Only]")
        expect(guest, "cat /sys/summary", '"kernel_release":"0.45.4"')
        expect(guest, "fetch", "Milestone 45d", "0.45.4")
        expect(guest, f"disk mount {partition} /mnt/uas", "Mounted /mnt/uas")
        guest.wait("USB UAS: completed two overlapping tagged commands")
        expect(guest, "cat /mnt/uas/note", "uas")
        assert "error " not in expect(guest, "write /mnt/uas/note persisted")
        command(guest, "cd /mnt/uas", prompt="gultall:/mnt/uas $ ")
        busy = command(guest, f"disk unmount {partition}", prompt="gultall:/mnt/uas $ ")
        assert "Volume is busy" in busy, busy
        expect(guest, "cd /")
        expect(guest, f"disk unmount {partition}", f"Unmounted {partition}")
        set_attached(guest, False)
        expect(guest, f"disk mount --read-only {partition} /mnt/uas", "error -2")
        before = guest.text()
        set_attached(guest, True)
        partition = wait_partition(guest, before)
        expect(guest, f"disk mount --read-only {partition} /mnt/uas", "Mounted /mnt/uas")
        expect(guest, "cat /mnt/uas/note", "persisted")
        before = guest.text()
        type_text(guest, "cat /mnt/uas/cold\n")
        guest.wait("USB transfer started")
        assert "USB transfer finished" not in guest.text()[len(before):]
        set_attached(guest, False)
        guest.wait("cat: /mnt/uas/cold: error -5")
        guest.wait(PROMPT, count=before.count(PROMPT) + 1)
        assert "USB transfer finished" not in guest.text()[len(before):]
        expect(guest, "cat /etc/version.jsonc", "Milestone 45d")
        partition = insert(guest, bot, "bot-media")
        expect(guest, f"disk mount --read-only {partition} /mnt/bot", "Mounted /mnt/bot")
        expect(guest, "cat /mnt/bot/note", "bot")
        expect(guest, f"disk unmount {partition}", f"Unmounted {partition}")
    print("Native QEMU UAS and Bulk-Only media read, write and unmount passed")


def qualify_mount_labels(image, output, accel):
    """Use a firmware-desktop image so mountd starts in the signed-in guest."""
    output.mkdir(parents=True)
    system = output / "system.img"
    shutil.copyfile(image, system)
    ext4 = media(output, "ext4")
    native_volume = output / "ext4.ext4"
    subprocess.run(["e2label", native_volume, "SHARED"], check=True)
    replace_partition(ext4, layout(ext4).parts[0], native_volume)

    partitions = []
    basic_data = UUID("ebd0a0a2-b9e5-4433-87c0-68b6b72699c7")
    for fs, label in (("fat", "SHARED"), ("exfat", "EXTERNAL")):
        volume = output / f"{fs}.bin"
        with volume.open("xb") as stream:
            stream.truncate(64 << 20)
        formatter = ["mkfs.fat", "-F", "32", "-n"] if fs == "fat" else ["mkfs.exfat", "-L"]
        subprocess.run([*formatter, label, volume], check=True)
        partitions.append((basic_data, uuid4(), fs, volume))
    foreign = disk_layout.create_image(output / "foreign.img", uuid4(), partitions)
    unlabeled = media(output, "unlabeled")

    # Control-character labels (R45D-02) across ext4, FAT32 and exFAT must
    # normalize to unlabeled and fall back to /mnt/<dev>, never /mnt/BACKUP.
    ctrl_ext4 = output / "ctrl_ext4.ext4"
    shutil.copyfile(native_volume, ctrl_ext4)
    subprocess.run(["e2label", ctrl_ext4, "BA\tCKUP"], check=True)
    ctrl_fat = output / "ctrl_fat.bin"
    with ctrl_fat.open("xb") as stream:
        stream.truncate(64 << 20)
    subprocess.run(["mkfs.fat", "-F", "32", "-n", "BACKUP", ctrl_fat], check=True)
    fat_bytes = bytearray(ctrl_fat.read_bytes())
    assert fat_bytes[71:82] == b"BACKUP     "
    replaced = fat_bytes.replace(b"BACKUP     ", b"BA\tCKUP    ")
    assert replaced != fat_bytes
    ctrl_fat.write_bytes(replaced)
    ctrl_exfat = output / "ctrl_exfat.bin"
    with ctrl_exfat.open("xb") as stream:
        stream.truncate(64 << 20)
    subprocess.run(["mkfs.exfat", "-L", "BACKUP", ctrl_exfat], check=True)
    exfat_bytes = bytearray(ctrl_exfat.read_bytes())
    old_exfat = b"\x83\x06" + "BACKUP".encode("utf-16le") + b"\x00\x00"
    new_exfat = b"\x83\x07" + "BA\tCKUP".encode("utf-16le")
    assert len(old_exfat) == len(new_exfat) and old_exfat in exfat_bytes
    ctrl_exfat.write_bytes(exfat_bytes.replace(old_exfat, new_exfat, 1))
    linux_data = UUID("0fc63daf-8483-4772-8e79-3d69d8477de4")
    ctrl_disk = disk_layout.create_image(
        output / "ctrl.img",
        uuid4(),
        [
            (linux_data, uuid4(), "ext4-ctrl", ctrl_ext4),
            (basic_data, uuid4(), "fat-ctrl", ctrl_fat),
            (basic_data, uuid4(), "exfat-ctrl", ctrl_exfat),
        ],
    )

    with boot(output, "guest", system, (), accel) as guest:
        guest.wait("BOOT 1: kernel entry", timeout=60)
        label_pixels(guest.capture("version"), "Milestone 45d", 181)
        guest.wait("init: desktop ready", timeout=75)
        before = guest.text()
        attach_uas(guest, ext4)
        wait_partition(guest, before)
        guest.wait("mountd: mounted /mnt/SHARED read-write")
        foreign_part = insert(guest, foreign, "foreign")
        duplicate = f"mountd: mounted /mnt/SHARED ({Path(foreign_part).name}) read-write"
        guest.wait(duplicate)
        guest.wait("mountd: mounted /mnt/EXTERNAL read-write")

        before = guest.text()
        guest.qmp("blockdev-add", {"node-name": "plain", "driver": "raw",
                                  "file": {"driver": "file", "filename": str(unlabeled)}})
        guest.qmp("device_add", {"driver": "usb-storage", "drive": "plain",
                                 "bus": "xhci.0", "port": "4", "id": "usb-plain"})
        partition = wait_partition(guest, before)
        guest.wait(f"mountd: mounted /mnt/{Path(partition).name} read-write")

        guest.qmp("device_del", {"id": "usb-foreign"})
        # Give the guest's 200 ms hot-plug poll time to observe the down edge.
        sleep(1)
        assert insert(guest, None, "foreign") == foreign_part
        guest.wait(duplicate, count=2)
        guest.wait("mountd: mounted /mnt/EXTERNAL read-write", count=2)

        guest.qmp("device_del", {"id": "usb-plain"})
        sleep(1)
        before = guest.text()
        guest.qmp("blockdev-add", {"node-name": "ctrl", "driver": "raw",
                                  "file": {"driver": "file", "filename": str(ctrl_disk)}})
        guest.qmp("device_add", {"driver": "usb-storage", "drive": "ctrl",
                                 "bus": "xhci.0", "port": "4", "id": "usb-ctrl"})
        ctrl_p1 = wait_partition(guest, before)
        ctrl_disk_name = Path(ctrl_p1).name[:-2]
        for idx in (1, 2, 3):
            message = f"mountd: mounted /mnt/{ctrl_disk_name}p{idx} read-write"
            guest.wait(message, count=before.count(message) + 1)
        assert "/mnt/BACKUP" not in guest.text()
    print("Labeled ext4, FAT32 and exFAT, duplicate, control-label fallback, unlabeled volumes, reconnect and splash passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="tcg")
    parser.add_argument("--mount-labels", action="store_true",
                        help="exercise the signed-in automounter and verify splash pixels")
    args = parser.parse_args()
    check = qualify_mount_labels if args.mount_labels else qualify
    check(args.image.resolve(), args.output.resolve(), args.accel)
