#!/usr/bin/env python3
"""Exercise native ext4 attachment lifetimes with a USB-backed running root."""

import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess
import time
from uuid import uuid4

import boot_configuration
from command_metadata import load_json
import disk_layout
import gultall
from qualify_m13a import type_text
from qualify_m27_usb_root import PROMPT, command
from qualify_m29a import boot, dialog, digest
from qualify_m29c import REVIEW, commit, enter, expect, move, size, step
from qualify_m30a import layout
from qualify_m34a import replace_partition
from qualify_m45a_recovery_mount import installed_recovery


def media(output, name):
    tree = output / name
    tree.mkdir()
    tree.chmod(0o777)
    file = tree / "note"
    file.write_text(name)
    file.chmod(0o666)
    (tree / "cold").write_bytes(b"USB transfer started\n" + b"x" * (2 << 20) + b"\nUSB transfer finished\n")
    volume = output / f"{name}.ext4"
    gultall.build_ext4(tree, volume, 64)
    return disk_layout.create_image(
        output / f"{name}.img", uuid4(),
        [(disk_layout.LINUX, uuid4(), name, volume)],
    )


def insert(guest, image, identifier):
    before = guest.text()
    if image is not None:
        guest.qmp("blockdev-add", {
            "node-name": identifier,
            "driver": "raw",
            "file": {"driver": "file", "filename": str(image)},
        })
    guest.qmp("device_add", {
        "driver": "usb-storage", "drive": identifier, "bus": "xhci.0",
        "port": "2", "id": f"usb-{identifier}",
    })
    token = "USB: published removable disk usb"
    guest.wait(token, count=before.count(token) + 1)
    match = re.search(r"USB: published removable disk (usb\d+)", guest.text()[len(before):])
    assert match, guest.text()[len(before):]
    return f"/dev/{match[1]}p1"


def unplug_during_read(guest, image):
    part = insert(guest, image, "held")
    expect(guest, f"disk mount --read-only {part} /mnt/held", "Mounted /mnt/held")
    before = guest.text()
    type_text(guest, "cat /mnt/held/cold\n")
    guest.wait("USB transfer started")
    assert "USB transfer finished" not in guest.text()[len(before):]
    guest.qmp("device_del", {"id": "usb-held"})
    guest.wait("cat: /mnt/held/cold: error -5")
    guest.wait(PROMPT, count=before.count(PROMPT) + 1)
    assert "USB transfer finished" not in guest.text()[len(before):]
    expect(guest, "cat /etc/version.jsonc", "Milestone 45a")
    expect(guest, "stat /mnt/held", "error -2")


def qualify(image, output, accel):
    output.mkdir(parents=True)
    system = output / "system.img"
    shutil.copyfile(image, system)
    first = media(output, "first")
    second = media(output, "replacement")
    held = media(output, "held-read")
    with boot(output, "hotplug", system, (), accel) as guest:
        guest.wait(PROMPT)
        expect(guest, "cat /etc/version.jsonc", "Milestone 45a")
        partition = insert(guest, first, "work")
        expect(guest, "disk list", partition)
        expect(guest, f"disk mount {partition} /mnt/work", "Mounted /mnt/work")
        expect(guest, "cat /mnt/work/note", "first")
        result = expect(guest, "write /mnt/work/note persisted")
        assert "error " not in result, result
        expect(guest, f"disk unmount {partition}", f"Unmounted {partition}")
        guest.qmp("device_del", {"id": "usb-work"})
        expect(guest, "cat /etc/version.jsonc", "Milestone 45a")
        expect(guest, f"disk unmount {partition}", "error -2")
        again = insert(guest, None, "work")
        assert again == partition
        expect(guest, f"disk mount {partition} /mnt/reconnected", "Mounted /mnt/reconnected")
        expect(guest, "cat /mnt/reconnected/note", "persisted")

        # Keep a reference to the mounted filesystem in the shell's cwd.
        command(guest, "cd /mnt/reconnected", prompt="gultall:/mnt/reconnected $ ")
        guest.qmp("device_del", {"id": "usb-work"})
        replacement = insert(guest, second, "new")
        assert replacement == partition
        before = guest.text()
        type_text(guest, "cat note\n")
        guest.wait("error -5", count=before.count("error -5") + 1)
        expect(guest, "cd /")
        expect(guest, "cat /mnt/reconnected/note", "error -2")
        expect(guest, f"disk mount --read-only {replacement} /mnt/replacement", "Mounted /mnt/replacement")
        expect(guest, "cat /mnt/replacement/note", "replacement")
        expect(guest, f"disk unmount {replacement}", f"Unmounted {replacement}")
        expect(guest, "cat /etc/version.jsonc", "Milestone 45a")
        guest.qmp("device_del", {"id": "usb-new"})
        expect(guest, f"disk unmount {replacement}", "error -2")
        unplug_during_read(guest, held)
    print("M45a native ext4 USB hot-plug, persistence, stale cwd and in-flight removal passed")


def policy_image(image, output, mode):
    system = output / "system.img"
    shutil.copyfile(image, system)
    esp, _, data = layout(system).parts
    path = f"{system}@@{esp.first * disk_layout.SECTOR}"
    native = boot_configuration.native(path)
    native.check_returncode()
    config = load_json(native.stdout, path, comments=True)
    for entry in config["entries"]:
        entry["options"] += " firmware-desktop"
    boot_configuration.store(path, config)
    if mode is not None:
        volume = disk_layout.extract_partition(system, data, output / "data.ext4")
        override = output / "mountd.jsonc"
        override.write_text(json.dumps({"version": 1, "automount": mode}))
        write = subprocess.run(
            ["debugfs", "-w", "-R", f"write {override} /etc/mountd.jsonc", volume],
            check=True, capture_output=True, text=True,
        )
        assert "Allocated inode:" in write.stdout, write
        replace_partition(system, data, volume)
    return system


def qualify_policy(image, output, accel):
    for mode in (None, "read-only", "off"):
        case = output / (mode or "default")
        case.mkdir(parents=True)
        system = policy_image(image, case, mode)
        external = media(case, "external")
        before = digest(external)
        with boot(case, "desktop", system, (), accel) as guest:
            guest.wait("init: automatic login admitted account=1000", timeout=75)
            guest.wait("init: desktop ready", timeout=60)
            if mode == "off":
                guest.wait("init service=mountd file=/etc/init/services/"
                           "mountd.jsonc: exited kind=1 status=0")
            part = insert(guest, external, "external")
            mount = f"mountd: mounted /mnt/{Path(part).name}"
            if mode == "off":
                assert mount not in guest.text()
                assert "mountd: stopped" not in guest.text()
            else:
                mounted = f"{mount} {mode or 'read-write'}"
                guest.wait(mounted)
                if mode is None:
                    qualify_session_rollover(guest, mounted)
        if mode in ("read-only", "off"):
            assert digest(external) == before, mode
    case = output / "recovery"
    case.mkdir(parents=True)
    system = installed_recovery(image, case)
    with boot(case, "recovery", system, (), accel) as guest:
        guest.wait("init: starting console recovery shell")
        guest.wait(PROMPT)
        part = insert(guest, media(case, "external"), "external")
        expect(guest, f"stat /mnt/{Path(part).name}", "error -2")
        expect(guest, f"disk mount --read-only {part} /mnt/recovery", "Mounted /mnt/recovery")
        expect(guest, "cat /mnt/recovery/note", "external")
        expect(guest, "write /mnt/recovery/note denied", "error -30")
        expect(guest, f"disk unmount {part}", f"Unmounted {part}")
        expect(guest, f"disk mount --read-write {part} /mnt/recovery", "Mounted /mnt/recovery")
        expect(guest, "write /mnt/recovery/note recovered")
        expect(guest, f"disk unmount {part}", f"Unmounted {part}")
        expect(guest, f"disk mount --read-only {part} /mnt/recovery", "Mounted /mnt/recovery")
        expect(guest, "cat /mnt/recovery/note", "recovered")
    qualify_cross_type_native(image, output / "cross-type-native", accel)
    print("M45a daemon default and machine overrides, and explicit recovery hot-plug mounts passed")


def qualify_cross_type_native(image, output, accel):
    output.mkdir(parents=True)
    external = output / "basic.img"
    with external.open("xb") as stream:
        stream.truncate(256 << 20)
    subprocess.run(
        [
            "sgdisk",
            "--new=1:2048:133119", "--typecode=1:0700",
            "--new=2:133120:264191", "--typecode=2:0700",
            external,
        ],
        check=True,
    )
    live = output / "live.img"
    shutil.copyfile(image, live)
    with boot(output, "format", live, (), accel) as guest:
        guest.wait(PROMPT)
        drive = insert(guest, external, "basic").removesuffix("p1")
        result = dialog(guest, f"format -T ext4 {drive}p1", True)
        assert "ext4 created and flushed." in result, result

    recovery = output / "recovery"
    recovery.mkdir()
    system = installed_recovery(image, recovery)
    with boot(recovery, "guest", system, (), accel) as guest:
        guest.wait("init: starting console recovery shell")
        guest.wait(PROMPT)
        drive = insert(guest, external, "basic").removesuffix("p1")
        expect(guest, f"disk mount --read-write {drive}p1 /mnt/basic", "Mounted /mnt/basic")
        result = expect(guest, "stat /mnt/basic/.trash")
        assert "error " not in result, result
        expect(guest, f"disk unmount {drive}p1", f"Unmounted {drive}p1")
        expect(guest, f"disk mount --read-only {drive}p1 /mnt/basic", "Mounted /mnt/basic")
        result = expect(guest, "stat /mnt/basic/.trash")
        assert "error " not in result, result
        expect(guest, f"disk unmount {drive}p1", f"Unmounted {drive}p1")
        expect(guest, f"disk mount --read-only {drive}p2 /mnt/blank", "error -95")

    desktop = output / "desktop"
    desktop.mkdir()
    system = policy_image(image, desktop, None)
    with boot(desktop, "guest", system, (), accel) as guest:
        guest.wait("init: desktop ready", timeout=75)
        part = insert(guest, external, "basic")
        name = Path(part).name
        disk = name.removesuffix("p1")
        guest.wait(f"mountd: mounted /mnt/{name} read-write")
        assert f"mountd: {disk}p2 mount failed" not in guest.text(), guest.text()

    volume = output / "basic.ext4"
    subprocess.run(
        ["dd", f"if={external}", f"of={volume}", "bs=1M", "skip=1", "count=64", "status=none"],
        check=True,
    )
    subprocess.run(["e2fsck", "-fn", volume], check=True)


def qualify_session_rollover(guest, mounted):
    # The production live image admits the public fixture account. Leave
    # the secondary drive connected while the login and mount are retired.
    for key in ("ctrl", "alt", "delete"):
        guest.key(key, True)
    for key in ("delete", "alt", "ctrl"):
        guest.key(key, False)
    time.sleep(0.4)
    guest.tap("right")
    guest.tap("ret")
    guest.wait("init: graphical sign-in ready")
    time.sleep(0.8)
    type_text(guest, "user")
    guest.tap("tab")
    type_text(guest, "password\n")
    guest.wait("init: manual login admitted account=1000")
    guest.wait("init: desktop ready", count=2)
    guest.wait(mounted, count=2)


def qualify_blank_media(image, output, accel):
    output.mkdir(parents=True)
    system = output / "system.img"
    shutil.copyfile(image, system)
    external = output / "blank.img"
    with external.open("xb") as stream:
        stream.truncate(256 << 20)
    formats = (("fat32", "fsck.fat"), ("exfat", "fsck.exfat"))
    with boot(output, "format", system, (), accel) as guest:
        guest.wait(PROMPT)
        drive = insert(guest, external, "external").removesuffix("p1")
        enter(guest, drive)
        size(guest, "131072 LBA", "New partition staged")
        move(guest, "down")
        size(guest, "131072 LBA", "New partition staged")
        step(guest, lambda: guest.tap("w"), REVIEW)
        commit(guest)
        for index, (filesystem, _) in enumerate(formats, 1):
            part = f"{drive}p{index}"
            expect(guest, "disk list", part)
            result = dialog(guest, f"format -T {filesystem} {part}", True)
            assert f"{filesystem} created and flushed." in result, result
    for part, (filesystem, tool) in zip(layout(external).parts, formats, strict=True):
        volume = disk_layout.extract_partition(external, part, output / f"volume.{filesystem}")
        subprocess.run([tool, "-n", volume], check=True)
    print("M45a GPT creation and FAT32/exFAT formatting on a runtime USB disk passed")
    return external


def qualify_foreign_media(image, output, accel):
    external = qualify_blank_media(image, output / "format", accel)
    recovery = output / "recovery"
    recovery.mkdir()
    system = installed_recovery(image, recovery)
    formats = ("fat32", "exfat")

    def confined_processes(guest):
        result = expect(guest, "cat /sys/processes")
        report, _ = json.JSONDecoder().raw_decode(result[result.index('{"version"'):])
        return {row["pid"] for row in report["processes"]
                if row["owner_scope"] == "system" and row["name_state"] == "withheld"}

    with boot(recovery, "guest", system, (), accel) as guest:
        guest.wait("init: starting console recovery shell")
        guest.wait(PROMPT)
        before = confined_processes(guest)
        drive = insert(guest, external, "external").removesuffix("p1")
        for index, filesystem in enumerate(formats, 1):
            part, mount = f"{drive}p{index}", f"/mnt/{filesystem}"
            expect(guest, f"disk mount --read-write {part} {mount}", f"Mounted {mount}")
            assert "error " not in expect(guest, f"mkdir {mount}/Folder")
            result = expect(guest, f"write {mount}/Folder/Original.txt {filesystem}-content")
            assert "error " not in result, result
            result = expect(guest, f"mv {mount}/Folder/Original.txt {mount}/Folder/LongFile.txt")
            assert "error " not in result, result
            expect(guest, f"cat {mount}/folder/longfile.txt", f"{filesystem}-content")
        assert len(confined_processes(guest) - before) == 2
        for index in (1, 2):
            part = f"{drive}p{index}"
            expect(guest, f"disk unmount {part}", f"Unmounted {part}")
        guest.qmp("device_del", {"id": "usb-external"})
        expect(guest, f"disk unmount {drive}p1", "error -2")
        assert insert(guest, None, "external") == f"{drive}p1"
        for index, filesystem in enumerate(formats, 1):
            part, mount = f"{drive}p{index}", f"/mnt/{filesystem}"
            expect(guest, f"disk mount --read-only {part} {mount}", f"Mounted {mount}")
            expect(guest, f"cat {mount}/Folder/LongFile.txt", f"{filesystem}-content")
            expect(guest, f"write {mount}/Folder/LongFile.txt denied", "error -30")
            expect(guest, f"disk unmount {part}", f"Unmounted {part}")
        assert confined_processes(guest) == before
    for part, filesystem in zip(layout(external).parts, formats, strict=True):
        volume = disk_layout.extract_partition(external, part, output / f"written.{filesystem}")
        tool = "fsck.fat" if filesystem == "fat32" else "fsck.exfat"
        subprocess.run([tool, "-n", volume], check=True)
    print("M45a per-volume FAT workers, long names, read-only mounts and reconnect passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="tcg")
    profile = parser.add_mutually_exclusive_group()
    profile.add_argument("--policy-only", action="store_true")
    profile.add_argument("--format-only", action="store_true")
    profile.add_argument("--fat-only", action="store_true")
    args = parser.parse_args()
    if args.policy_only:
        check = qualify_policy
    elif args.format_only:
        check = qualify_blank_media
    elif args.fat_only:
        check = qualify_foreign_media
    else:
        check = qualify
    check(args.image, args.output.resolve(), args.accel)
