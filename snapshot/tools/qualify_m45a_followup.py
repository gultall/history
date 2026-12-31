#!/usr/bin/env python3
"""Exercise USB class dispatch, legacy layouts and isolated FAT failure paths."""

import argparse
from pathlib import Path
import shutil
import struct
import subprocess
import time

import gultall
from qualify_m13a import type_text
from qualify_m29a import digest
from qualify_m45a_hotplug import PROMPT, boot, expect, insert, installed_recovery, media, policy_image

SECTOR = 512
VOLUME_BLOCKS = 131072


def format_volume(path, filesystem, label=None):
    with path.open("xb") as stream:
        stream.truncate(VOLUME_BLOCKS * SECTOR)
    if filesystem == "fat32":
        executable = ["mkfs.fat", "-F", "32"]
        if label:
            executable += ["-n", label]
    else:
        executable = ["mkfs.exfat"]
        if label:
            executable += ["-L", label]
    subprocess.run([*executable, path], check=True, stdout=subprocess.DEVNULL)


def table(*entries):
    result = bytearray(SECTOR)
    result[510:] = b"\x55\xaa"
    for slot, (kind, first, blocks) in enumerate(entries):
        struct.pack_into("<B3xB3xII", result, 446 + slot * 16, 0, kind, first, blocks)
    return result


def fixtures(output):
    fat, exfat = output / "bare.fat32", output / "bare.exfat"
    format_volume(fat, "fat32", "FATVOL")
    format_volume(exfat, "exfat", "EXFATVOL")
    media(output, "native")
    ext4 = output / "native.ext4"
    subprocess.run(["e2label", ext4, "EXT4VOL"], check=True)
    extended = 135168
    second = 270336
    drive = output / "legacy.img"
    with drive.open("xb") as stream:
        stream.truncate(430080 * SECTOR)
        stream.write(table((0x0c, 2048, VOLUME_BLOCKS), (0x0f, extended, 278528)))
        stream.seek(extended * SECTOR)
        stream.write(table((0x07, 2048, VOLUME_BLOCKS), (0x0f, second - extended, 133120)))
        stream.seek(second * SECTOR)
        stream.write(table((0x83, 2048, VOLUME_BLOCKS)))
        for first, path in ((2048, fat), (extended + 2048, exfat), (second + 2048, ext4)):
            stream.seek(first * SECTOR)
            with path.open("rb") as volume:
                shutil.copyfileobj(volume, stream)
    return drive, (fat, exfat, ext4)


def write(guest, command):
    result = expect(guest, command)
    assert "error -" not in result, result


def remove(guest, identifier, part):
    guest.qmp("device_del", {"id": f"usb-{identifier}"})
    expect(guest, f"disk unmount {part}", "error -2")


def reject_malformed_layouts(guest, output):
    for name in ("protective", "cyclic"):
        image = output / f"{name}.img"
        with image.open("xb") as stream:
            stream.truncate(32768 * SECTOR)
            if name == "protective":
                stream.write(table((0xee, 1, 32767), (0x0c, 2048, 1024)))
            else:
                stream.write(table((0x0f, 2048, 16384)))
                for record in (2048, 6144):
                    stream.seek(record * SECTOR)
                    stream.write(table((0x0c, 2048, 1024), (0x0f, 4096, 10240)))
        part = insert(guest, image, name)
        listing = expect(guest, "disk list", part.removesuffix("p1"))
        assert part not in listing and f"{part.removesuffix('p1')}p5" not in listing, listing
        remove(guest, name, part)


def reject_non_gpt_format(guest, part, image):
    before = digest(image)
    for filesystem in ("ext4", "fat32", "exfat"):
        result = expect(guest, f"format -T {filesystem} {part}", "error -95")
        assert "replaces the existing filesystem" not in result, result
    expect(guest, f"/tests/fat_isolation_probe format-reject {part}",
           "Non-GPT format ioctls rejected with EOPNOTSUPP.")
    assert digest(image) == before, (part, image)


def class_and_authority(image, output, drive, bare, accel):
    system = output / "live.img"
    shutil.copyfile(image, system)
    with boot(output, "class", system, (), accel) as guest:
        guest.wait(PROMPT)
        guest.qmp("device_add", {
            "driver": "usb-kbd", "id": "unclaimed", "bus": "xhci.0", "port": "2",
        })
        guest.wait("enumeration: Unsupported")
        guest.qmp("device_del", {"id": "unclaimed"})
        expect(guest, "cat /etc/version.jsonc", "Milestone 45a")
        part = insert(guest, drive, "external")
        expect(guest, f"/tests/fat_isolation_probe {part}",
               "Ordinary process denied all volume worker operations.")
        reject_non_gpt_format(guest, part, drive)
        expect(guest, "cat /sys/summary", "0.45.1")
        expect(guest, "fetch", "0.45.1")
        remove(guest, "external", part)
        bare_part = insert(guest, bare[0], "bare-reject")
        reject_non_gpt_format(guest, bare_part, bare[0])
        remove(guest, "bare-reject", bare_part)
        reject_malformed_layouts(guest, output)


def append_and_replace(guest, mount):
    target = f"{mount}/target.txt"
    source = f"{mount}/source.txt"
    backup_name = f"{mount}/GULTALL-RENAME-0000000000000000.BAK"
    write(guest, f"write {backup_name} existing-backup-name")
    write(guest, f"write {source} replacement")
    write(guest, f"mv {source} {backup_name}")
    expect(guest, f"cat {backup_name}", "replacement")
    write(guest, f"write {target} initial")
    write(guest, f"write --append {target} first")
    write(guest, f"write --append {target} second")
    write(guest, f"/tests/fat_isolation_probe append {target}")
    expect(guest, f"cat {target}", "initialfirstsecondABC")
    write(guest, f"write {source} replacement")
    write(guest, f"mv {source} {target}")
    expect(guest, f"cat {source}", "error -2")
    expect(guest, f"cat {target}", "replacement")
    failing = f"{mount}/.m45a-fail-rename"
    write(guest, f"write {failing} source-preserved")
    expect(guest, f"mv {failing} {target}", "error -13")
    expect(guest, f"cat {target}", "replacement")
    expect(guest, f"cat {failing}", "source-preserved")
    write(guest, f"mkdir {mount}/dir1")
    write(guest, f"mkdir {mount}/dir2")
    write(guest, f"write {mount}/dir1/moved.txt directory-content")
    write(guest, f"write {mount}/dir2/preserve.txt preserved")
    expect(guest, f"/tests/fat_isolation_probe {mount}/dir1 {mount}/dir2", "error -39")
    expect(guest, f"cat {mount}/dir2/preserve.txt", "preserved")
    write(guest, f"rm {mount}/dir2/preserve.txt")
    write(guest, f"/tests/fat_isolation_probe {mount}/dir1 {mount}/dir2")
    expect(guest, f"cat {mount}/dir2/moved.txt", "directory-content")


def automount_non_gpt(image, output, drive, accel):
    output.mkdir()
    system = policy_image(image, output, None)
    with boot(output, "desktop", system, (), accel) as guest:
        guest.wait("init: desktop ready", timeout=75)
        first = Path(insert(guest, drive, "external")).name
        disk = first.removesuffix("p1")
        for index in (1, 5, 6):
            guest.wait(f"mountd: mounted /mnt/{disk}p{index} read-write")


def write_count(guest):
    return next(backend["stats"]["wr_bytes"] for backend in guest.qmp("query-blockstats")
                if backend.get("qdev", "").startswith("/machine/peripheral/usb-legacy/"))


def insert_write_fixture(guest, drive):
    # Cap the secondary drive so QMP can remove it with the guest copy still
    # running, even on a host with a fast backing filesystem.
    guest.qmp("object-add", {
        "qom-type": "throttle-group", "id": "secondary-rate",
        "limits": {"bps-write": 65536},
    })
    guest.qmp("blockdev-add", {
        "node-name": "legacy-raw", "driver": "raw",
        "file": {"driver": "file", "filename": str(drive)},
    })
    guest.qmp("blockdev-add", {
        "node-name": "legacy", "driver": "throttle", "throttle-group": "secondary-rate",
        "file": "legacy-raw",
    })
    return insert(guest, None, "legacy")


def unplug_during_write(guest):
    before = guest.text()
    prior = write_count(guest)
    type_text(guest, "cp /bin/compositor /mnt/disk-write/unfinished.bin\n")
    until = time.monotonic() + 20
    while time.monotonic() < until:
        if write_count(guest) >= prior + 16 * 1024:
            break
        assert guest.text().count(PROMPT) == before.count(PROMPT), guest.text()[len(before):]
        time.sleep(.01)
    else:
        raise AssertionError("copy never submitted a write to the secondary drive")
    assert guest.text().count(PROMPT) == before.count(PROMPT)
    guest.qmp("device_del", {"id": "usb-legacy"})
    guest.wait(PROMPT, count=before.count(PROMPT) + 1)
    result = guest.text()[len(before):]
    assert "error -5" in result or "Input/output error" in result, result
    expect(guest, "cat /etc/version.jsonc", "Milestone 45a")


def recovery_cases(image, output, drive, bare, accel):
    system = installed_recovery(image, output)
    with boot(output, "recovery", system, (), accel) as guest:
        guest.wait("init: starting console recovery shell")
        guest.wait(PROMPT)
        for index, volume in enumerate(bare):
            identifier = f"bare{index}"
            part = insert(guest, volume, identifier)
            expect(guest, "disk list", part)
            expect(guest, f"disk mount --read-only {part} /mnt/bare", "Mounted /mnt/bare")
            if index == 2:
                expect(guest, "cat /mnt/bare/note", "native")
                before = guest.text()
                type_text(guest, f"/tests/fat_isolation_probe removed {part} /mnt/bare/note\n")
                guest.wait("REMOVAL READY")
                guest.qmp("device_del", {"id": f"usb-{identifier}"})
                guest.wait("Removed handle ENODEV and retained file EIO verified.")
                guest.wait(PROMPT, count=before.count(PROMPT) + 1)
                expect(guest, f"disk unmount {part}", "error -2")
                continue
            else:
                expect(guest, "write /mnt/bare/refused denied", "error -30")
                expect(guest, "write --append /mnt/bare/refused denied", "error -30")
            expect(guest, f"disk unmount {part}", f"Unmounted {part}")
            remove(guest, identifier, part)

        disk = insert_write_fixture(guest, drive).removesuffix("p1")
        listing = expect(guest, "disk list")
        for index, name, label in ((1, "fat32", "FATVOL"), (5, "exfat", "EXFATVOL"), (6, "ext4", "EXT4VOL")):
            part, mount = f"{disk}p{index}", f"/mnt/{name}"
            assert part in listing, listing
            mode = "read-only" if index == 6 else "read-write"
            expect(guest, f"disk mount --{mode} {part} {mount}", f"Mounted {mount}")
            expect(
                guest,
                f"/tests/fat_isolation_probe label {part} {label}",
                "Volume label query verified.",
            )
            if index == 6:
                expect(guest, f"cat {mount}/note", "native")
            else:
                append_and_replace(guest, mount)
                expect(
                    guest,
                    f"/tests/fat_isolation_probe stable-inode {mount} target.txt",
                    "FAT stable inode identity verified across forget and lookup.",
                )
                expect(
                    guest,
                    f"/tests/fat_isolation_probe remove-expected {mount}/cond_rm.txt",
                    "FAT conditional remove and replacement protection verified.",
                )
        expect(guest, "cat /mnt/fat32/.m45a-stop-worker", "error -5")
        expect(guest, "cat /mnt/exfat/target.txt", "replacement")
        expect(guest, "cat /mnt/ext4/note", "native")
        expect(guest, "stat /mnt/fat32", "error -2")
        expect(guest, f"disk mount --read-write {disk}p1 /mnt/disk-write", "Mounted /mnt/disk-write")
        unplug_during_write(guest)

    for index, method in ((0, "fsck.fat"), (1, "fsck.exfat")):
        subprocess.run([method, "-n", bare[index]], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True,
                        help="build with GULTALL_M45A_FS_TESTS=1")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("tcg", "kvm"), default="tcg")
    args = parser.parse_args()
    assert args.image.is_file()
    args.output.mkdir(parents=True)
    output = args.output.resolve()
    drive, bare = fixtures(output)
    class_and_authority(args.image, output, drive, bare, args.accel)
    automount_non_gpt(args.image, output / "automount", drive, args.accel)
    recovery_cases(args.image, output, drive, bare, args.accel)
    print("M45a class dispatch, non-GPT media, FAT append and replacement, and worker isolation passed")


if __name__ == "__main__":
    main()
