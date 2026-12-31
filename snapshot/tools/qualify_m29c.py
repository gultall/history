#!/usr/bin/env python3
"""Drive the staged GPT editor on USB-booted Gultall with disposable NVMe images."""

import argparse
import hashlib
from pathlib import Path
import re
import shutil
import subprocess
from uuid import UUID
from zlib import crc32

import gultall
from qualify_m11c import Guest
from qualify_m12c import label_pixels
from qualify_m13a import type_text
from qualify_m16 import pixel
from qualify_m18a import Desktop
from qualify_m19b import A, cell_origin, type_text as graphical_text
from qualify_m19c import BLACK, GRAY, bar
from qualify_m26 import arm_flush_error, once_flush_error
from qualify_m27_usb_root import PROMPT, command
from qualify_m29a import boot, dialog, digest, mount, unmount

DISK = "/dev/nvme0"
SPARE = "/dev/nvme1"
VERSION = "Milestone 29c"
MENU = "W Review  Q Quit"
REVIEW = "Write GPT? [No]"
FIRST = (2048, 67583)
OTHER = (393216, 401407)
NEW = {2: (67584, 114687), 3: (114688, 194559), 5: (401408, 466943)}


def fixture(path):
    with path.open("xb") as stream:
        stream.truncate(256 << 20)
    subprocess.run(["sgdisk", "--new=1:2048:67583", "--typecode=1:8300",
                    "--change-name=1:Keep existing", "--attributes=1:set:60",
                    "--new=4:393216:401407", "--typecode=4:8300",
                    "--change-name=4:Keep separate", path], check=True)
    with path.open("r+b") as stream:
        stream.seek(OTHER[0] * 512)
        stream.write(b"unrelated existing partition")


def snapshot(path):
    with path.open("rb") as stream:
        mbr, primary = stream.read(512), stream.read(512)
        entries = stream.read(16384)
        alternate_lba = int.from_bytes(primary[32:40], "little")
        stream.seek((alternate_lba - 32) * 512)
        assert stream.read(len(entries)) == entries
        alternate = stream.read(512)
        for header in (primary, alternate):
            assert int.from_bytes(header[88:92], "little") == crc32(entries)
            length = int.from_bytes(header[12:16], "little")
            assert int.from_bytes(header[16:20], "little") == crc32(
                header[:16] + bytes(4) + header[20:length])
        hashes = []
        for first, last in (FIRST, OTHER):
            stream.seek(first * 512)
            h = hashlib.sha256()
            for _ in range((last - first + 1) // 8):
                h.update(stream.read(4096))
            hashes.append(h.digest())
    return mbr, primary[56:72], entries, hashes


def expect(guest, line, *tokens):
    result = command(guest, line)
    assert all(token in result for token in tokens), result
    return result


def step(guest, action, token):
    before = guest.text()
    action()
    guest.wait(token, count=before.count(token) + 1)
    return guest.text()[len(before):]


def enter(guest, disk=DISK):
    result = step(guest, lambda: type_text(guest, f"disk edit {disk}\n"), MENU)
    assert "\x1b[2J" in result and "Partition" in result and disk in result, result
    return result


def move(guest, key, count=1):
    for _ in range(count):
        result = step(guest, lambda: guest.tap(key), MENU)
    return result


def field(guest, key, prompt, value, expected):
    step(guest, lambda: guest.tap(key), prompt)
    result = step(guest, lambda: type_text(guest, value + "\n"), expected)
    assert expected in result, result
    return result


def size(guest, value, expected):
    return field(guest, "n", "New size (LBA, MB, GB)", value, expected)


def stage(guest):
    move(guest, "down") # p1 to following free span
    size(guest, "24 MB", "New partition staged")
    move(guest, "down")
    size(guest, "0.04 GB", "New partition staged")
    move(guest, "down", 3) # gap, existing p4, then its trailing free span
    size(guest, "65536 LBA", "New partition staged")


def review(guest):
    reviewed = step(guest, lambda: guest.tap("w"), REVIEW)
    for index, (first, last) in NEW.items():
        assert re.search(rf"p{index} +new +{first} +{last}", reviewed), reviewed
    return reviewed


def commit(guest):
    return step(guest, lambda: guest.tap("y"), PROMPT)


def field_overflow(guest):
    enter(guest)
    field(guest, "m", "GPT name", "Archive 7", "Metadata change staged")
    step(guest, lambda: guest.tap("m"), "GPT name")
    rejected = step(guest, lambda: type_text(guest, "a" * 40), "Input too long")
    assert "Backspace / Esc" in rejected, rejected
    for key in ("q", "w", "y", "ret"):
        result = step(guest, lambda: guest.tap(key), "> " + "a" * 36)
        assert PROMPT not in result and REVIEW not in result, result
    cancelled = step(guest, lambda: guest.tap("esc"), "Name Archive 7")
    assert "GPT name" not in cancelled, cancelled

    step(guest, lambda: guest.tap("m"), "GPT name")
    step(guest, lambda: type_text(guest, "a" * 37), "Input too long")
    step(guest, lambda: guest.tap("backspace"), "GPT name")
    recovered = step(guest, lambda: type_text(guest, "B\n"), "Metadata change staged")
    assert "Name " + "a" * 35 + "B" in recovered, recovered
    undone = step(guest, lambda: guest.tap("u"), "Last change undone")
    assert "Name Archive 7" in undone, undone
    assert "No changes written." in step(guest, lambda: guest.tap("q"), PROMPT)


def complete_review(guest):
    enter(guest)
    field(guest, "m", "GPT name", "Archive 7", "Metadata change staged")
    reviewed = step(guest, lambda: guest.tap("w"), REVIEW)
    for pattern in (r"p1 +was +2048 +67583", r"p1 +edit +2048 +67583",
                    r"p4 +393216 +401407"):
        assert re.search(pattern, reviewed), reviewed
    step(guest, lambda: guest.tap("down"), "Name Archive 7")
    step(guest, lambda: guest.tap("down"), "Name Keep separate")
    step(guest, lambda: guest.tap("ret"), "Write declined")
    reviewed = step(guest, lambda: guest.tap("w"), REVIEW)
    assert re.search(r"p1 +edit +2048 +67583", reviewed), reviewed
    step(guest, lambda: guest.tap("down"), "Name Archive 7")
    assert "No changes written." in step(guest, lambda: guest.tap("q"), PROMPT)


def formatted(guest, part):
    result = dialog(guest, f"format -T ext4 {part}", True)
    assert "ext4 created and flushed." in result, result


def contents(guest, part, name, token, *, write):
    mount(guest, part, name)
    if write:
        expect(guest, f"write /mnt/{name}/saved {token}")
    expect(guest, f"cat /mnt/{name}/saved", token)
    unmount(guest, part)


def overwrite_alternate(guest, disk):
    alternate = disk.stat().st_size - 512
    result = guest.qmp("human-monitor-command", {
        "command-line": f'qemu-io disk0 "write -P 0xff {alternate} 512"',
    })
    assert not result.strip(), result
    return digest(disk)


def changed_media(output, source, accel):
    usb = output / "stale-usb.img"
    shutil.copyfile(source, usb)
    disk = output / "stale-disk.img"
    fixture(disk)
    with boot(output, "stale-layout", usb, (disk,), accel) as guest:
        guest.wait(PROMPT)
        enter(guest)
        stage(guest)
        review(guest)
        # Simulate a change by another disk owner while the dialog is open.
        corrupted = overwrite_alternate(guest, disk)
        refused = step(guest, lambda: guest.tap("y"), PROMPT)
        assert "The disk layout changed." in refused and "error -116" in refused, refused
        assert digest(disk) == corrupted
        # The write did not retire the current nodes or attempt a repair.
        expect(guest, "ls /dev", "nvme0p1", "nvme0p4")
    print(f"{accel}: changed on-disk GPT rejected before writes or node retirement PASS", flush=True)


def interrupted_write(output, source, accel):
    usb = output / "interrupted-usb.img"
    shutil.copyfile(source, usb)
    disk = output / "interrupted-disk.img"
    fixture(disk)
    original = snapshot(disk)
    config = output / "flush-error.conf"
    once_flush_error(config)
    with boot(output, "interrupted-write", usb, (disk,), accel, first_blkdebug=config) as guest:
        guest.wait(PROMPT)
        enter(guest)
        stage(guest)
        review(guest)
        arm_flush_error(guest, disk, "disk0")
        result = step(guest, lambda: guest.tap("y"), PROMPT)
        assert "error -5" in result and "devices refreshed" not in result, result
        nodes = expect(guest, "ls /dev")
        assert "nvme0p" not in nodes, nodes
        expect(guest, f"disk rescan {DISK}", "error -95")
        with disk.open("rb") as stream:
            stream.seek(1024)
            assert stream.read(16384) == original[2], "primary changed before alternate flush"
    print(f"{accel}: alternate flush failure leaves the primary intact and nodes unpublished PASS",
          flush=True)


def run(output, source, accel, probe_image, *, version=VERSION, require_ioctl=False):
    output.mkdir(parents=True)
    usb = output / "usb.img"
    shutil.copyfile(source, usb)
    disk, spare = output / "disk.img", output / "spare.img"
    fixture(disk)
    with spare.open("xb") as stream:
        stream.truncate(64 << 20)
    with boot(output, "editor", usb, (disk, spare), accel) as guest:
        guest.wait(f"SPLASH ready: {version}")
        label_pixels(guest.capture("splash-version"), version, 181)
        guest.wait("USB: device-scoped VT-d block device ready")
        guest.wait(PROMPT)
        assert f"OS VERSION: {version}" in guest.text()
        expect(guest, "cat /etc/version.jsonc", version)
        expect(guest, "man --plain disk", "full-screen table", "empty GPT", "PARTUUID")
        expect(guest, "disk edit /dev/usb0", "disk has mounted volumes", "error -16")

        formatted(guest, DISK + "p1")
        mount(guest, DISK + "p1", "existing")
        expect(guest, "write /mnt/existing/saved preserved-file")
        expect(guest, f"disk edit {DISK}", "disk has mounted volumes", "error -16")
        expect(guest, "df /mnt/existing/saved", DISK + "p1")
        unmount(guest, DISK + "p1")
        before = digest(disk)
        original = snapshot(disk)

        field_overflow(guest)
        complete_review(guest)
        assert digest(disk) == before

        assert "268.435 MB" in enter(guest)
        moved = move(guest, "down")
        assert "\x1b[3;1H" in moved and "\x1b[2J" not in moved, moved
        invalid = "Invalid size"
        for value in ("0", "-10 MB", "13. LBA", "1.5 LBA", "1 TB", "1 2 MB"):
            size(guest, value, invalid)
        size(guest, "18446744073709551616", "Size overflow")
        size(guest, "18446744073710 MB", "Size overflow")
        size(guest, "9 GB", "Size exceeds")
        rounded = size(guest, "1 MB", "New partition staged")
        assert re.search(r"p2 +new +67584 +69631 +2048", rounded), rounded
        step(guest, lambda: guest.tap("u"), "Last change undone")

        exact = size(guest, "1 LBA", "New partition staged")
        assert re.search(r"p2 +new +67584 +67584 +1", exact), exact
        step(guest, lambda: guest.tap("u"), "Last change undone")
        # The final region ends before an aligned boundary.
        assert "Max 62.897 MB" in move(guest, "down", 2)
        near_end = size(guest, "62.89 MB", "New partition staged")
        assert re.search(r"p2 +new +401408 +524240 +122833", near_end), near_end
        step(guest, lambda: guest.tap("u"), "Last change undone")
        # The displayed maximum must be a size the operator can enter.
        capacity = size(guest, "62.897 MB", "New partition staged")
        assert re.search(r"p2 +new +401408 +524253 +122846", capacity), capacity
        step(guest, lambda: guest.tap("u"), "Last change undone")
        move(guest, "up", 3)
        stage(guest)
        review(guest)
        guest.capture("write-confirmation")
        step(guest, lambda: guest.tap("ret"), "Write declined")
        quit_result = step(guest, lambda: guest.tap("q"), PROMPT)
        assert "No changes written." in quit_result and digest(disk) == before

        enter(guest)
        stage(guest)
        quit_result = step(guest, lambda: guest.tap("q"), PROMPT)
        assert "No changes written." in quit_result and digest(disk) == before

        enter(guest)
        stage(guest)
        review(guest)
        written = commit(guest)
        assert "GPT written and partition devices refreshed." in written, written

        new = snapshot(disk)
        assert new[:2] == original[:2] and new[3] == original[3]
        for index in range(1, 129):
            offset = (index - 1) * 128
            entry = new[2][offset:offset + 128]
            if index in NEW:
                assert tuple(int.from_bytes(entry[i:i+8], "little") for i in (32, 40)) == NEW[index]
            else:
                assert entry == original[2][offset:offset + 128]
        output_check = subprocess.check_output(["sgdisk", "--verify", disk], text=True)
        assert "No problems found" in output_check, output_check
        listing = expect(guest, "disk list", "PG29-0")
        nodes = expect(guest, "ls /dev")
        for index, (first, last) in {1: FIRST, 4: OTHER, **NEW}.items():
            assert f"{DISK}p{index}  LBA {first}-{last}" in listing, listing
            assert f"nvme0p{index}" in nodes, nodes
        expect(guest, f"fsck check {DISK}p1", "Safe to mount")
        contents(guest, DISK + "p1", "existing", "preserved-file", write=False)
        for index, token in ((2, "separate-second"), (5, "separate-fifth")):
            part = f"{DISK}p{index}"
            formatted(guest, part)
            contents(guest, part, f"new{index}", token, write=True)
            contents(guest, part, f"new{index}", token, write=False)

        enter(guest)
        move(guest, "down", 2) # p2, then adjacent p3
        field(guest, "r", "Resize delta", "+1 MB", "Resize staged")
        enlarged = step(guest, lambda: guest.tap("w"), REVIEW)
        assert re.search(r"p3 +edit +114688 +196513", enlarged), enlarged
        assert "GPT written and partition devices refreshed." in commit(guest)
        expect(guest, "disk list", f"{DISK}p3  LBA 114688-196513")
        enter(guest)
        move(guest, "down", 2)
        field(guest, "r", "Resize delta", "-2048 LBA", "Resize staged")
        field(guest, "r", "Resize delta", "-100 GB", "Shrink must")
        field(guest, "r", "Resize delta", "+100 GB", "Insufficient adjacent")
        field(guest, "t", "Type: linux", "esp", "Metadata change staged")
        field(guest, "m", "GPT name", "Edited ESP", "Metadata change staged")
        identity = "aabbccdd-eeff-4abc-8000-123456789abc"
        field(guest, "i", "PARTUUID: new", identity, "Metadata change staged")
        move(guest, "down", 2) # gap, p4
        step(guest, lambda: guest.tap("d"), "Delete staged")
        reviewed = step(guest, lambda: guest.tap("w"), REVIEW)
        for pattern in (r"p3 +was +114688 +196513", r"p3 +edit +114688 +194465",
                        r"p4 +del +393216 +401407"):
            assert re.search(pattern, reviewed), reviewed
        assert "GPT written and partition devices refreshed." in commit(guest)
        edited = snapshot(disk)
        assert edited[3][1] == original[3][1], "delete wrote data inside the partition"
        assert edited[2][3 * 128:4 * 128] == bytes(128)
        third = edited[2][2 * 128:3 * 128]
        assert UUID(bytes_le=third[:16]) == UUID("c12a7328-f81f-11d2-ba4b-00a0c93ec93b")
        assert UUID(bytes_le=third[16:32]) == UUID(identity)
        assert third[56:].decode("utf-16-le").rstrip("\0") == "Edited ESP"
        expect(guest, "disk list", f"{DISK}p3  LBA 114688-194465")
        refused = dialog(guest, f"format -T ext4 {DISK}p3", True)
        assert "error -95" in refused, refused

        enter(guest, SPARE)
        step(guest, lambda: guest.tap("b"), "Empty GPT staged")
        step(guest, lambda: guest.tap("w"), REVIEW)
        assert "GPT written and partition devices refreshed." in commit(guest)
        enter(guest, SPARE)
        step(guest, lambda: guest.tap("f"), "New partition staged")
        filled = step(guest, lambda: guest.tap("w"), REVIEW)
        assert re.search(r"p1 +new +2048 +131038", filled), filled
        assert "GPT written and partition devices refreshed." in commit(guest)
        expect(guest, "disk list", f"{SPARE}p1  LBA 2048-131038")
        enter(guest, SPARE)
        step(guest, lambda: guest.tap("b"), "Empty GPT staged")
        blank = step(guest, lambda: guest.tap("w"), REVIEW)
        assert re.search(r"p1 +del +2048 +131038", blank), blank
        assert "GPT written and partition devices refreshed." in commit(guest)
        assert "nvme1p1" not in expect(guest, "ls /dev")
    print(f"{accel}: splash, staged GPT edits, cancellation, byte preservation, "
          "node refresh, ext4 mounts, resize, delete, metadata and blank/fill PASS", flush=True)
    changed_media(output, source, accel)
    interrupted_write(output, source, accel)

    if probe_image:
        control_probe(output, probe_image, accel, require_ioctl=require_ioctl)

    graphical(output, source, accel)
    decimal_alignment(output, source, accel)


def control_probe(output, source, accel, *, require_ioctl=False):
    probe_usb = output / "probe-usb.img"
    shutil.copyfile(source, probe_usb)
    disk = output / "probe-disk.img"
    fixture(disk)
    before = digest(disk)
    original = snapshot(disk)
    with boot(output, "probe", probe_usb, (disk,), accel) as guest:
        guest.wait(PROMPT)
        transport = ["M29d block ioctl request and retired syscall PASS"] if require_ioctl else []
        expect(guest, "/tests/block_control_probe", *transport,
               "M29a block handle rights and stale revisions PASS",
               "M29c GPT append validation and isolation PASS",
               "M29c full GPT write validation and isolation PASS")
        assert digest(disk) == before
        expect(guest, "/tests/block_control_probe 1", "M29c direct GPT append and publication PASS")
        expect(guest, "disk list", f"{DISK}p2  LBA 67584-69631", f"{DISK}p3  LBA 401408-405503")
        appended = snapshot(disk)
        assert appended[:2] == original[:2] and appended[3] == original[3]
        assert appended[2][:128] == original[2][:128] and appended[2][384:] == original[2][384:]
        ids = {UUID(bytes_le=original[1])}
        for i in (0, 1, 2, 3):
            entry = appended[2][i * 128:(i + 1) * 128]
            assert UUID(bytes_le=entry[:16]) == UUID("0fc63daf-8483-4772-8e79-3d69d8477de4")
            ident = UUID(bytes_le=entry[16:32])
            assert ident.int and ident not in ids
            ids.add(ident)
        verified = subprocess.check_output(["sgdisk", "--verify", disk], text=True)
        assert "No problems found" in verified, verified

        # Change only the media. The guest retains the revision and nodes from Append.
        committed = digest(disk)
        corrupted = overwrite_alternate(guest, disk)
        assert corrupted != committed
        expect(guest, "/tests/block_control_probe 2",
               "M29c GPT replace rejected changed media at current revision PASS")
        expect(guest, "ls /dev", *(f"nvme0p{i}" for i in range(1, 5)))
        assert digest(disk) == corrupted
    print(f"{accel}: block control rejection isolation, direct Append and stale Replace PASS",
          flush=True)


def graphical(output, source, accel):
    system = output / "desktop-system.img"
    disk = output / "desktop-disk.img"
    shutil.copyfile(source, system)
    fixture(disk)
    options = [
        "-cpu", "qemu64,+nx,+fxsr,+sse,+sse2,+rdrand",
        "-drive", f"if=none,id=spare,format=raw,cache=writeback,file={str(disk).replace(',', ',,')}",
        "-device", "virtio-blk-pci,disable-legacy=on,drive=spare,addr=08.0",
    ]
    with Guest(4, "graphical-terminal", root=output, system_image=system, graphics=True,
               accel=accel, debug_exit=False, ram=1024, extra_options=options) as guest:
        guest.wait("init: desktop ready", timeout=60)
        desktop = Desktop(guest)
        desktop.menu()
        desktop.click(25, desktop.app_y(0))
        desktop.see("shell", lambda im: bar(im, A, len(PROMPT), 2, GRAY))

        def selected(image, row):
            x, y = cell_origin(A, 1, row)
            return pixel(image, x + 4, y + 5) == bytes.fromhex("0000aa")

        graphical_text(guest, "disk edit /dev/vd1\n")
        desktop.see("existing-selected", lambda im: selected(im, 4))
        desktop.key("down")
        desktop.see("free-selected-in-place", lambda im: selected(im, 5) and not selected(im, 4))
        desktop.drag(552, 328, 472, 328)
        desktop.key("l")
        desktop.see("narrower-grid", lambda im: selected(im, 5))
        desktop.key("n")
        graphical_text(guest, "5 MB\n")
        desktop.key("w")
        desktop.see("write-review", lambda im: selected(im, 3))
        desktop.key("down")
        desktop.see("review-new-partition", lambda im: selected(im, 4) and not selected(im, 3))
        desktop.key("y")
        desktop.see("restored-shell", lambda im: (
            all(not selected(im, row) for row in range(11))
            and any(bar(im, A, len(PROMPT), row, GRAY) for row in range(4))
            and pixel(im, *cell_origin(A, 0, 10)) == BLACK
        ))
    third = snapshot(disk)[2][128:256]
    assert tuple(int.from_bytes(third[i:i+8], "little") for i in (32, 40)) == (67584, 77823)
    print(f"{accel}: visual in-place redraw and write from graphical Terminal PASS", flush=True)


def decimal_alignment(output, source, accel):
    usb = output / "decimal-usb.img"
    disk = output / "decimal-disk.img"
    shutil.copyfile(source, usb)
    with disk.open("xb") as stream:
        stream.truncate(32_000_000_000)
    with boot(output, "decimal-alignment", usb, (disk,), accel) as guest:
        guest.wait(PROMPT)
        assert "32.000 GB" in enter(guest)
        step(guest, lambda: guest.tap("b"), "Empty GPT staged")
        assert "12.001 GB" in size(guest, "12 GB", "size aligned")
        move(guest, "down")
        size(guest, "12 GB", "size aligned")
        staged = step(guest, lambda: guest.tap("w"), REVIEW)
        assert re.search(r"p1 +new +2048 +23441407 +23439360", staged), staged
        assert re.search(r"p2 +new +23441408 +46880767 +23439360", staged), staged
        assert "GPT written and partition devices refreshed." in commit(guest)
        expect(guest, "disk list", f"{DISK}p1  LBA 2048-23441407",
               f"{DISK}p2  LBA 23441408-46880767")
    print(f"{accel}: decimal capacity and adjacent 12 GB partitions on a 32 GB disk PASS",
          flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--probe-image", type=Path,
                        help="system image built with GULTALL_M29A_CONTROL_TESTS=1")
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    run(args.output.resolve(), args.image.resolve(), args.accel,
        args.probe_image.resolve() if args.probe_image else None)


if __name__ == "__main__":
    main()
