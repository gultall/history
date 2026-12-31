#!/usr/bin/env python3
"""Exercise File Manager multi-item Cut confirmation and conflict choices."""

import argparse
from pathlib import Path
import shutil
import subprocess
import time

from PIL import Image

from qualify_m45a_followup import SECTOR, VOLUME_BLOCKS, format_volume
from qualify_m45a_hotplug import boot, insert


QCODE = {
    "/": "slash",
    ".": "dot",
    "-": "minus",
    " ": "spc",
    "\n": "ret",
}


def save_png(guest, out, name):
    ppm = guest.capture(name)
    image = Image.open(ppm)
    png = out / f"{name}.png"
    image.save(png)
    return image


def key_tap(guest, key):
    guest.qmp("send-key", {"keys": [{"type": "qcode", "data": key}]})
    time.sleep(0.08)


def key_combo(guest, *keys):
    guest.qmp("send-key", {"keys": [{"type": "qcode", "data": key} for key in keys]})
    time.sleep(0.15)


def type_keys(guest, text):
    for ch in text:
        key_tap(guest, QCODE.get(ch, ch))


def launch_search(guest, query):
    key_tap(guest, "meta_l")
    time.sleep(0.35)
    type_keys(guest, query)
    time.sleep(0.35)
    key_tap(guest, "ret")
    time.sleep(1.0)


def build_fixture(out):
    fat_src = out / "p1.fat32"
    exfat_pad = out / "p2.exfat"
    fat_dst = out / "p5.fat32"
    format_volume(fat_src, "fat32", "DISKSET2026")
    format_volume(exfat_pad, "exfat", "DISKSET2026")
    format_volume(fat_dst, "fat32", "DISKSET2026")

    sample = out / "sample.txt"
    sample.write_bytes(bytes(range(256)) * 256 + b"m45a-cut-sample")
    for name in ("beta.txt", "delta.txt", "ledger.txt"):
        subprocess.run(["mcopy", "-i", str(fat_src), str(sample), f"::/{name}"], check=True)

    preexisting = out / "preexisting.txt"
    preexisting.write_bytes(b"preexisting-destination-ledger\n")
    subprocess.run(["mcopy", "-i", str(fat_dst), str(preexisting), "::/ledger.txt"], check=True)

    usb_disk = out / "dual.img"
    with usb_disk.open("wb") as stream:
        stream.truncate((4096 + 5 * VOLUME_BLOCKS) * SECTOR)
    sgdisk = ["sgdisk", "--clear"]
    for i in range(5):
        sgdisk.extend([
            f"--new={i + 1}:{2048 + i * VOLUME_BLOCKS}:+{VOLUME_BLOCKS}",
            f"--typecode={i + 1}:0700",
        ])
    subprocess.run(sgdisk + [str(usb_disk)], check=True)
    with usb_disk.open("r+b") as stream:
        stream.seek(2048 * SECTOR)
        for part in (fat_src, exfat_pad, fat_src, exfat_pad, fat_dst):
            with part.open("rb") as source:
                shutil.copyfileobj(source, stream)
    return usb_disk, sample.read_bytes(), preexisting.read_bytes()


def mdir_names(usb_disk, partition_index):
    offset = (2048 + (partition_index - 1) * VOLUME_BLOCKS) * SECTOR
    out = subprocess.check_output(
        ["mdir", "-b", "-i", f"{usb_disk}@@{offset}", "::"],
        text=True,
    )
    return sorted(line.strip().removeprefix("::/").lower() for line in out.splitlines() if line.strip())


def mtype_bytes(usb_disk, partition_index, name):
    offset = (2048 + (partition_index - 1) * VOLUME_BLOCKS) * SECTOR
    return subprocess.check_output(
        ["mtype", "-i", f"{usb_disk}@@{offset}", f"::/{name}"],
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True, help="desktop.img")
    parser.add_argument("--overwrite", action="store_true", help="replace the conflicting FAT file")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("tcg", "kvm"), default="kvm")
    args = parser.parse_args()
    assert args.image.is_file()
    args.output.mkdir(parents=True)
    out = args.output.resolve()

    usb_disk, sample_bytes, preexisting_bytes = build_fixture(out)
    system = out / "desktop.img"
    shutil.copyfile(args.image, system)

    with boot(out, "cut_confirm", system, (), args.accel) as guest:
        guest.wait("init: desktop ready", timeout=90)
        part = insert(guest, usb_disk, "dual")
        disk = Path(part).name.removesuffix("p1")
        guest.wait(f"mountd: mounted /mnt/{disk}p1 read-write", timeout=45)
        guest.wait(f"mountd: mounted /mnt/{disk}p5 read-write", timeout=45)
        time.sleep(0.5)

        # Dismiss Welcome dialog.
        key_tap(guest, "esc")
        time.sleep(0.3)

        launch_search(guest, "file manager")
        key_combo(guest, "ctrl", "l")
        type_keys(guest, f"/mnt/{disk}p1\n")
        time.sleep(1.2)

        # Select all three files and Cut.
        key_combo(guest, "ctrl", "a")
        time.sleep(0.8)
        save_png(guest, out, "01-selected")
        key_combo(guest, "ctrl", "x")
        time.sleep(0.8)

        # Navigate to destination partition with colliding ledger.txt.
        key_combo(guest, "ctrl", "l")
        type_keys(guest, f"/mnt/{disk}p5\n")
        time.sleep(1.0)
        save_png(guest, out, "02-dest-before")

        # First Paste: open multi-item confirmation, inspect top and bottom, then cancel with Escape.
        key_combo(guest, "ctrl", "v")
        time.sleep(0.8)
        img_top = save_png(guest, out, "03-confirm-top")
        key_tap(guest, "end")
        time.sleep(0.5)
        img_bottom = save_png(guest, out, "04-confirm-bottom")
        assert img_top.tobytes() != img_bottom.tobytes(), (
            "confirmation dialog did not scroll when End was pressed"
        )
        key_tap(guest, "esc")
        time.sleep(0.8)
        img_after_cancel = save_png(guest, out, "05-after-cancel")
        assert img_after_cancel.tobytes() != img_top.tobytes(), (
            "Escape did not dismiss the move confirmation dialog"
        )

        # Second Paste: Cut offer must still be intact after cancellation.
        key_combo(guest, "ctrl", "v")
        time.sleep(0.8)
        img_reopened = save_png(guest, out, "06-confirm-reopened")
        assert img_reopened.tobytes() == img_top.tobytes(), (
            "Cut offer was not preserved after cancellation"
        )

        # Tab from safe default (No) to Yes, then confirm with Enter.
        key_tap(guest, "tab")
        time.sleep(0.4)
        save_png(guest, out, "07-confirm-yes")
        key_tap(guest, "ret")
        time.sleep(4.0)
        save_png(guest, out, "08-collision")
        if args.overwrite:
            key_tap(guest, "tab")  # Skip to Overwrite.
        key_tap(guest, "ret")
        time.sleep(3)
        save_png(guest, out, "09-result")

    # Verify both partitions offline after closing QEMU.
    src_names = mdir_names(usb_disk, 1)
    dst_names = mdir_names(usb_disk, 5)
    assert src_names == ([] if args.overwrite else ["ledger.txt"]), src_names
    assert dst_names == ["beta.txt", "delta.txt", "ledger.txt"], (
        f"unexpected destination listing: {dst_names}"
    )
    if not args.overwrite:
        assert mtype_bytes(usb_disk, 1, "ledger.txt") == sample_bytes, "source ledger.txt altered"
    assert mtype_bytes(usb_disk, 5, "beta.txt") == sample_bytes, "beta.txt byte mismatch"
    assert mtype_bytes(usb_disk, 5, "delta.txt") == sample_bytes, "delta.txt byte mismatch"
    expected = sample_bytes if args.overwrite else preexisting_bytes
    assert mtype_bytes(usb_disk, 5, "ledger.txt") == expected, "wrong ledger after collision"
    print("M45a multi-item Cut confirmation, cancellation, and collision check passed")


if __name__ == "__main__":
    main()
