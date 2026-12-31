#!/usr/bin/env python3
"""Exercise filesystem reporting, offline repair and salvage on USB-booted Gultall."""

import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
from uuid import uuid4

import disk_layout
import gultall
import qualify_m24_replay
from qualify_m12c import label_pixels
from qualify_m23 import FEATURES, crc32c, debug, run
from qualify_m27_usb_root import PROMPT, command
from qualify_m29a import boot, dialog, digest, mount, unmount

FIRST = "/dev/nvme0p1"
SECOND = "/dev/nvme1p1"
VERSION = "Milestone 29b"
SPARSE_SIZE = 5 * 4096 + 5


def partition(volume, disk, *additional):
    return disk_layout.create_image(disk, uuid4(), [
        (disk_layout.LINUX, uuid4(), image.stem, image) for image in (volume, *additional)
    ], exclusive=True)


def allocation_fixtures(output):
    clean = output / "groups.raw"
    with clean.open("xb") as stream:
        stream.truncate(64 * 1024 * 1024)
    run("mke2fs", "-q", "-F", "-t", "ext4", "-b", "4096", "-g", "8192", "-I", "256",
        "-O", FEATURES + ",has_journal", "-E", "lazy_itable_init=0", clean)
    journal = output / "initialize-journal.conf"
    run("debugfs", "-w", "-f", journal, clean)
    run("e2fsck", "-fn", clean)
    groups = run("dumpe2fs", clean)
    inodes = int(re.search(r"Inodes per group:\s+(\d+)", groups)[1])
    assert re.search(r"^Group 1:.*\bINODE_UNINIT\b", groups, re.MULTILINE)
    last = int(re.search(r"Inode: (\d+)", debug(clean, "stat /lost+found"))[1])
    fixtures = [clean]
    for name, group, unused in (
        ("allocated-suffix", 0, inodes - last + 1),
        ("out-of-range-suffix", 0, inodes + 1),
        ("uninitialized-suffix", 1, inodes - 1),
    ):
        image = output / f"{name}.raw"
        shutil.copyfile(clean, image)
        with image.open("r+b") as stream:
            stream.seek(1024 + 0x68)
            seed = stream.read(16) + group.to_bytes(4, "little")
            offset = 4096 + group * 32
            stream.seek(offset)
            descriptor = bytearray(stream.read(32))
            old_crc = int.from_bytes(descriptor[30:], "little")
            descriptor[30:] = bytes(2)
            assert crc32c(seed + descriptor) & 0xffff == old_crc
            descriptor[28:30] = unused.to_bytes(2, "little")
            descriptor[30:] = (crc32c(seed + descriptor) & 0xffff).to_bytes(2, "little")
            stream.seek(offset)
            stream.write(descriptor)
        fixtures.append(image)
    return fixtures


def fixture(output):
    replay_output = output / "fixtures"
    replay_output.mkdir()
    qualify_m24_replay.ROOT = replay_output
    pending = qualify_m24_replay.fixture()
    clean = replay_output / "changed.raw"
    journal = replay_output / "initialize-journal.conf"
    journal.write_text("journal_open -c -v 3\njournal_close\n")
    run("debugfs", "-w", "-f", journal, clean)
    debug(clean, f"set_inode_field /growth size {SPARSE_SIZE}", write=True)
    run("e2fsck", "-fn", clean)

    full = replay_output / "full.raw"
    shutil.copyfile(clean, full)
    debug(full, "mkdir /usage", write=True)
    debug(full, "ln /padding /usage/large", write=True)
    debug(full, "unlink /padding", write=True)
    debug(full, "write /dev/null /usage/no-space", write=True)
    free = qualify_m24_replay.free_blocks(full)
    debug(full, f"fallocate /usage/large 0 {free - 1}", write=True)
    assert qualify_m24_replay.free_blocks(full) == 0
    run("e2fsck", "-fn", full)

    damaged = replay_output / "damaged.raw"
    shutil.copyfile(clean, damaged)
    block = int(debug(damaged, "bmap /right 0").splitlines()[-1])
    with damaged.open("r+b") as stream:
        stream.seek(block * 4096 + 9)
        byte = stream.read(1)
        stream.seek(-1, os.SEEK_CUR)
        stream.write(bytes([byte[0] ^ 1]))
    expected = debug(clean, "stat /right/after")
    inode = int(re.search(r"Inode: (\d+)", expected)[1])
    sparse = int(re.search(r"Inode: (\d+)", debug(clean, "stat /growth"))[1])
    return (partition(full, output / "full.img"),
            partition(pending, output / "pending.img"),
            partition(damaged, output / "damaged.img", *allocation_fixtures(replay_output)),
            inode, sparse)


def assert_command(guest, line, *tokens):
    result = command(guest, line)
    assert all(token in result for token in tokens), result
    return result


def ready(guest, *, pixels=False, version=VERSION):
    if pixels:
        guest.wait(f"SPLASH ready: {version}")
        label_pixels(guest.capture("splash-version"), version, 181)
    guest.wait("USB: device-scoped VT-d block device ready")
    guest.wait(PROMPT)
    assert f"OS VERSION: {version}" in guest.text()
    if pixels:
        assert_command(guest, "cat /etc/version.jsonc", version)


def extract(disk, target, index=1):
    with disk.open("rb") as stream:
        layout = disk_layout.read_layout(stream)
    part = layout.parts[index - 1]
    return disk_layout.extract_partition(disk, part, target)


def path_checks(guest):
    base = "/data/m29b-usage"
    link = "/data/m29b-dir"
    keyboard = "/dev/keyboard-i8042"
    assert_command(guest, f"mkdir {base}")
    assert_command(guest, f"write {base}/receipt expense")
    assert_command(guest, f"ln -s {base} {link}")
    assert_command(guest, f"du {base}/receipt/", f"{base}/receipt/", "error -20")
    assert_command(guest, f"du {link} {link}/",
                   f"0\t{link}\n", f"8192\t{link}/\n")
    assert_command(guest, f"du -h {link}//", f"8 KiB\t{link}//\n")
    assert_command(guest, f"df {keyboard}", f"{keyboard}  mount=/dev  ",
                   "type=devfs  capacity unavailable")
    assert_command(guest, f"cat {keyboard}", "error -13")
    assert_command(guest, "du /dev", "0\t/dev\n")


def run_checks(output, source, accel, *, version=VERSION):
    usb = output / "usb.img"
    shutil.copyfile(source, usb)
    full, pending, damaged, inode, sparse = fixture(output)
    full_hash, pending_hash, damaged_hash = map(digest, (full, pending, damaged))
    with boot(output, "space-and-repair", usb, (full, pending), accel) as guest:
        ready(guest, pixels=True, version=version)
        path_checks(guest)
        assert_command(guest, f"fsck check {FIRST}", "Safe to mount")
        mount(guest, FIRST, "full")
        assert_command(guest, "df /mnt/full/usage /data /",
                       f"mount=/mnt/full  volume={FIRST}  disk=/dev/nvme0", "free=0 bytes",
                       "mount=/data  volume=/dev/usb0p3", "mount=/  volume=/dev/usb0p2")
        usage = assert_command(guest, "du /mnt/full /mnt", "\t/mnt/full/usage",
                               "mount boundary\t/mnt/full")
        assert int(re.search(r"^(\d+)\t/mnt/full/usage$", usage, re.MULTILINE)[1]) > 32 * 1024 * 1024
        assert_command(guest, "write /mnt/full/usage/no-space no-space", "error -28")
        assert_command(guest, f"fsck check {FIRST}", "error -16")
        assert_command(guest, f"fsck repair {FIRST}", "partition is mounted", "error -16")
        unmount(guest, FIRST)
        assert digest(full) == full_hash, "full-volume diagnostics or refused operation modified media"

        assert_command(guest, f"fsck check {SECOND}", "Interrupted write", "Unsafe to mount")
        assert digest(pending) == pending_hash, "read-only inspection modified the pending fixture"
        canceled = dialog(guest, f"fsck repair {SECOND}", False)
        assert "No changes written." in canceled, canceled
        assert digest(pending) == pending_hash, "canceled repair modified the pending fixture"
        repaired = dialog(guest, f"fsck repair {SECOND}", True)
        assert "Replayed the committed journal transaction." in repaired, repaired
        assert "Safe to mount" in repaired, repaired
        assert_command(guest, f"fsck check {SECOND}", "Safe to mount")
        mount(guest, SECOND, "replayed")
        assert_command(guest, "cat /mnt/replayed/right/after", qualify_m24_replay.CONTENTS)
        assert_command(guest, "cat /mnt/replayed/left/before", "error -2")
        assert_command(guest, "cat /mnt/replayed/alias", qualify_m24_replay.CONTENTS)
        unmount(guest, SECOND)

    repaired = extract(pending, output / "repaired.ext4")
    run("e2fsck", "-fn", repaired)
    assert debug(repaired, "cat /right/after").splitlines()[-1] == qualify_m24_replay.CONTENTS

    with boot(output, "unresolved-and-salvage", usb, (damaged, full), accel) as guest:
        ready(guest, version=version)
        assert_command(guest, "fsck check /dev/nvme0p2", "Safe to mount")
        for part, group in ((3, 0), (4, 0), (5, 1)):
            result = assert_command(guest, f"fsck check /dev/nvme0p{part}",
                                    "Unsafe to mount", f"allocation metadata, group {group}")
            assert "Safe to mount" not in result, result
        assert digest(damaged) == damaged_hash, "allocation audit modified its source"
        assert_command(guest, f"fsck check {FIRST}", "Unsafe to mount", "directory inode")
        refused = dialog(guest, f"fsck repair {FIRST}", True)
        assert "Unresolved damage" in refused and "Replayed" not in refused, refused
        assert_command(guest, f"fsck recoverable {FIRST}", f"inode {inode}  ", "bytes readable")
        mount(guest, SECOND, "full")
        assert_command(guest, f"fsck recover {FIRST} {inode} /mnt/full/no-room",
                       "partial file", "error -28")
        assert_command(guest, f"fsck recover {FIRST} {inode} /data/m29b-salvaged", "Recovered inode")
        assert_command(guest, "cat /data/m29b-salvaged", qualify_m24_replay.CONTENTS)
        assert_command(guest, f"fsck recover {FIRST} {inode} /data/m29b-salvaged", "error -17")
        assert_command(guest, f"fsck recover {FIRST} {sparse} /data/m29b-sparse", "Recovered inode")
        assert_command(guest, "du /data/m29b-sparse", "4096\t/data/m29b-sparse")
        assert_command(guest, f"fsck check {FIRST}", "Unsafe to mount", "directory inode")

    assert digest(damaged) == damaged_hash, "inspection, refused repair or salvage wrote the source"
    data = extract(usb, output / "usb-data.ext4", index=3)
    actual = subprocess.check_output(["debugfs", "-R", "cat /m29b-salvaged", data],
                                     stderr=subprocess.DEVNULL)
    assert actual == (qualify_m24_replay.CONTENTS + "\n").encode()
    holes = subprocess.check_output(["debugfs", "-R", "cat /m29b-sparse", data],
                                    stderr=subprocess.DEVNULL)
    assert holes == b"seed\n" + bytes(SPARSE_SIZE - 5)
    root = extract(usb, output / "usb-system.ext4", index=2)
    packaged = subprocess.check_output(["debugfs", "-R", "cat /etc/version.jsonc", root],
                                      stderr=subprocess.DEVNULL)
    assert packaged == (gultall.ROOT / "config/version.jsonc").read_bytes()
    print(f"{accel}: full-volume attribution, preserved inspection, replay, and exact salvage PASS")


def run_abi_probe(output, image, accel, *, version=VERSION):
    usb = output / "probe-usb.img"
    shutil.copyfile(image, usb)
    disk = output / "damaged.img"
    before = digest(disk)
    with boot(output, "abi-probe", usb, (disk,), accel) as guest:
        ready(guest, version=version)
        guest.wait("M29b storage ABI and input isolation PASS")
        guest.wait("qualification-storage-fixture.jsonc: exited kind=1 status=0")
    assert digest(disk) == before, "ABI rejection tests modified their source"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--probe-image", type=Path, help="image built with GULTALL_M29B_TESTS=1")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True)
    run_checks(output, args.image.resolve(), args.accel)
    if args.probe_image:
        run_abi_probe(output, args.probe_image.resolve(), args.accel)


if __name__ == "__main__":
    main()
