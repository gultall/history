#!/usr/bin/env python3
"""Exercise explicit native volume mounts from the protected recovery shell."""

import argparse
from pathlib import Path
import subprocess
from uuid import uuid4

import disk_layout
import gultall
from qualify_m13a import type_text
from qualify_m27_usb_root import PROMPT
from qualify_m29a import boot, digest
from qualify_m29c import expect
from qualify_m32a_power import expect_off


def installed_recovery(image, output):
    with image.open("rb") as stream:
        layout = disk_layout.read_layout(stream)
    efi, root, data = layout.parts
    efi_bytes = disk_layout.extract_partition(image, efi, output / "efi.img")
    root_bytes = disk_layout.extract_partition(image, root, output / "root.ext4")
    subprocess.run(["debugfs", "-w", "-R", "rm /gultall.install", root_bytes], check=True)
    invalid = output / "invalid-data.img"
    with invalid.open("xb") as stream:
        stream.truncate(data.blocks * disk_layout.SECTOR)
    return disk_layout.create_image(
        output / "recovery.img",
        layout.identity,
        [(part.kind, part.identity, part.name, source)
         for part, source in zip(layout.parts, (efi_bytes, root_bytes, invalid), strict=True)],
    )


def qualify(image, output, accel):
    output.mkdir(parents=True)
    system = installed_recovery(image, output)
    tree = output / "media"
    tree.mkdir()
    note = tree / "note"
    note.write_text("before")
    note.chmod(0o666)
    volume = output / "media.ext4"
    gultall.build_ext4(tree, volume, 64)
    disk = disk_layout.create_image(
        output / "media.img", uuid4(), [(disk_layout.LINUX, uuid4(), "Recovery media", volume)]
    )
    original = digest(disk)
    part = "/dev/nvme0p1"
    with boot(output, "recovery", system, (disk,), accel) as guest:
        guest.wait("init: starting console recovery shell")
        guest.wait(PROMPT)
        expect(guest, f"shell -c 'disk mount --read-only {part} /mnt/recover'", "error -13")
        expect(guest, f"disk mount --read-only {part} /mnt/recover", "Mounted /mnt/recover")
        expect(guest, "cat /mnt/recover/note", "before")
        expect(guest, "write /mnt/recover/note denied", "error -30")
        expect(guest, f"disk unmount {part}", f"Unmounted {part}")
        assert digest(disk) == original
        expect(guest, f"disk mount {part} /mnt/backup", "Mounted /mnt/backup")
        result = expect(guest, "write /mnt/backup/note saved")
        assert "error " not in result, result
        expect(guest, f"disk unmount {part}", f"Unmounted {part}")
        expect(guest, f"disk mount --read-only {part} /mnt/recover", "Mounted /mnt/recover")
        expect(guest, "cat /mnt/recover/note", "saved")
        type_text(guest, "shutdown\n")
        expect_off(guest)
    print("Recovery mount grants, read-only protection and writable ext4 persistence passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="tcg")
    args = parser.parse_args()
    qualify(args.image, args.output.resolve(), args.accel)
