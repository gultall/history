#!/usr/bin/env python3
"""Focused guest qualification for Linux ext4 permissions, set-ID clearing, and format labels."""

import argparse
from pathlib import Path
import re
import shutil
import subprocess
from uuid import uuid4

import disk_layout
import gultall
from qualify_m27_usb_root import PROMPT
from qualify_m29a import boot, dialog, digest
from qualify_m29c import expect
from qualify_m45a_hotplug import insert


# Minimal valid Linux POSIX ACL v2 (user::rw-, group::r--, other::r--).
POSIX_ACL_V2 = (
    b"\x02\x00\x00\x00"
    b"\x01\x00\x06\x00\xff\xff\xff\xff"
    b"\x04\x00\x04\x00\xff\xff\xff\xff"
    b"\x20\x00\x04\x00\xff\xff\xff\xff"
)


def make_linux_ext4_disk(output: Path) -> Path:
    volume = output / "linux.ext4"
    with volume.open("xb") as stream:
        stream.truncate(256 << 20)
    subprocess.run(
        ["mkfs.ext4", "-F", "-q", "-b", "4096", "-L", "LinuxPerm", str(volume)],
        check=True,
    )
    files = {
        "public": b"public-ok\n",
        "private": b"secret-1000\n",
        "posix_acl": b"acl-protected\n",
        "setid_write": b"original-content\n",
        "setid_append": b"base-line\n",
        "setid_trunc": b"truncate-me\n",
        "check_unicode.sh": (
            'format -T ext4 -L "123456789012345é" /dev/nvme0p1\n'
            'format -T exfat -L "1234567890\U0001f332" /dev/nvme0p3\n'
            'format -T fat32 -L "€URO" /dev/nvme0p2\n'
        ).encode("utf-8"),
    }
    staging = output / "staging"
    staging.mkdir()
    script_lines = []
    for name, content in files.items():
        src = staging / name
        src.write_bytes(content)
        script_lines.append(f"write {src} /{name}")
    acl_hex = "".join(f"\\x{byte:02x}" for byte in POSIX_ACL_V2)
    script_lines.extend([
        "set_inode_field /public mode 0100644",
        "set_inode_field /public uid 0",
        "set_inode_field /private mode 0100600",
        "set_inode_field /private uid 1000",
        "set_inode_field /posix_acl mode 0100644",
        "set_inode_field /posix_acl uid 0",
        f'ea_set /posix_acl system.posix_acl_access "{acl_hex}"',
        "set_inode_field /setid_write mode 0106777",
        "set_inode_field /setid_write uid 0",
        "set_inode_field /setid_write gid 0",
        "set_inode_field /setid_append mode 0104777",
        "set_inode_field /setid_append uid 0",
        "set_inode_field /setid_append gid 0",
        "set_inode_field /setid_trunc mode 0102777",
        "set_inode_field /setid_trunc uid 0",
        "set_inode_field /setid_trunc gid 0",
        "set_inode_field /check_unicode.sh mode 0100644",
    ])
    script = output / "debugfs.cmd"
    script.write_text("\n".join(script_lines) + "\n")
    subprocess.run(
        ["debugfs", "-w", "-f", str(script), str(volume)],
        check=True,
        capture_output=True,
        text=True,
    )
    subprocess.run(["e2fsck", "-fn", str(volume)], check=True)
    return disk_layout.create_image(
        output / "linux.img",
        uuid4(),
        [(disk_layout.LINUX, uuid4(), "linux-ext4", volume)],
    )


def make_format_disk(output: Path) -> Path:
    disk = output / "format.img"
    with disk.open("xb") as stream:
        stream.truncate(256 << 20)
    subprocess.run(
        [
            "sgdisk",
            "--new=1:2048:133119", "--typecode=1:8300",
            "--new=2:133120:264191", "--typecode=2:0700",
            "--new=3:264192:395263", "--typecode=3:0700",
            str(disk),
        ],
        check=True,
        capture_output=True,
    )
    return disk


def debugfs_stat_mode_and_size(volume: Path, path: str) -> tuple[str, int]:
    out = subprocess.check_output(
        ["debugfs", "-R", f"stat {path}", str(volume)],
        text=True,
    )
    mode_match = re.search(r"Mode:\s+(0\d+)", out)
    size_match = re.search(r"Size:\s+(\d+)", out)
    assert mode_match and size_match, out
    return mode_match.group(1), int(size_match.group(1))


def debugfs_cat(volume: Path, path: str) -> bytes:
    return subprocess.check_output(["debugfs", "-R", f"cat {path}", str(volume)])


def prepare_output_dir(output: Path) -> Path:
    if output.is_symlink() or output.exists():
        raise FileExistsError(f"refusing to overwrite existing output path: {output}")
    output.mkdir(parents=True, exist_ok=False)
    return output.resolve()


def run(image: Path, output: Path, accel: str) -> None:
    image = image.resolve()
    output = prepare_output_dir(output)
    system = output / "boot.img"
    shutil.copyfile(image, system)
    linux_disk = make_linux_ext4_disk(output)
    format_disk = make_format_disk(output)

    with boot(output, "storage", system, (format_disk,), accel) as guest:
        guest.wait(PROMPT)

        # Part A: Linux ext4 read-only vs writable permissions and set-ID clearing.
        part = insert(guest, linux_disk, "linux")
        expect(guest, f"disk mount --read-only {part} /mnt/linux", "Mounted /mnt/linux")
        expect(guest, "cat /mnt/linux/public", "public-ok")
        expect(guest, "cat /mnt/linux/private", "error -13")
        expect(guest, "cat /mnt/linux/posix_acl", "error -13")
        expect(guest, f"disk unmount {part}", f"Unmounted {part}")

        expect(guest, f"disk mount {part} /mnt/linux", "Mounted /mnt/linux")
        expect(guest, "cat /mnt/linux/public", "public-ok")
        expect(guest, "cat /mnt/linux/private", "error -13")
        expect(guest, "cat /mnt/linux/posix_acl", "error -13")
        result = expect(guest, "write /mnt/linux/setid_write changed")
        assert "error " not in result, result
        result = expect(guest, "echo extra >> /mnt/linux/setid_append")
        assert "error " not in result, result
        result = expect(guest, 'write /mnt/linux/setid_trunc ""')
        assert "error " not in result, result

        # Part B: Format label validation errors (no confirmation prompt, disk untouched).
        before = digest(format_disk)
        invalid_cases = [
            ('format -T ext4 -L 12345678901234567 /dev/nvme0p1', "error -36"),
            ('format -T ext4 -L ' + ('a' * 45) + ' /dev/nvme0p1', "error -36"),
            ('format -T fat32 -L 123456789012 /dev/nvme0p2', "error -36"),
            ('format -T exfat -L 123456789012 /dev/nvme0p3', "error -36"),
            ('format -T ext4 -L " bad" /dev/nvme0p1', "error -22"),
            ('format -T fat32 -L "no name" /dev/nvme0p2', "error -22"),
            ('format -T fat32 -L "BAD*NAME" /dev/nvme0p2', "error -22"),
            ('format -T exfat -L "BAD:NAME" /dev/nvme0p3', "error -22"),
        ]
        for cmd, expected_err in invalid_cases:
            expect(guest, cmd, expected_err)
        unicode_out = expect(guest, "shell /mnt/linux/check_unicode.sh", "error -36", "error -22")
        assert unicode_out.count("error -36") == 2 and unicode_out.count("error -22") == 1, unicode_out
        assert digest(format_disk) == before, "invalid label modified disk"

        # Valid labels for all three filesystems (including decline check).
        declined = dialog(guest, 'format -T ext4 -L "Declined" /dev/nvme0p1', False)
        assert "No changes written." in declined, declined
        assert digest(format_disk) == before, "declined format modified disk"

        for index, (fs, label) in enumerate(
            [
                ("ext4", "Gultall-Ext4"),
                ("fat32", "GULTALL_FAT"),
                ("exfat", "ExFATLabel!"),
            ],
            1,
        ):
            res = dialog(guest, f'format -T {fs} -L "{label}" /dev/nvme0p{index}', True)
            assert f"{fs} created and flushed." in res, res

        expect(guest, f"disk unmount {part}", f"Unmounted {part}")
        guest.qmp("device_del", {"id": "usb-linux"})

    # Verify Part A on-disk Linux ext4 state.
    extracted_linux = output / "linux-after.ext4"
    subprocess.run(
        [
            "dd", f"if={linux_disk}", f"of={extracted_linux}",
            "bs=1M", "skip=1", "count=256", "status=none",
        ],
        check=True,
    )
    subprocess.run(["e2fsck", "-fn", str(extracted_linux)], check=True)

    mode, size = debugfs_stat_mode_and_size(extracted_linux, "/setid_write")
    assert mode == "0777", f"expected set-ID bits cleared on write, got {mode}"
    assert debugfs_cat(extracted_linux, "/setid_write") == b"changed", (
        debugfs_cat(extracted_linux, "/setid_write")
    )

    mode, size = debugfs_stat_mode_and_size(extracted_linux, "/setid_append")
    assert mode == "0777", f"expected setuid cleared on append, got {mode}"
    assert debugfs_cat(extracted_linux, "/setid_append") == b"base-line\nextra\n", (
        debugfs_cat(extracted_linux, "/setid_append")
    )

    mode, size = debugfs_stat_mode_and_size(extracted_linux, "/setid_trunc")
    assert mode == "0777", f"expected setgid cleared on truncate, got {mode}"
    assert size == 0, f"expected size 0 after truncate, got {size}"

    # Verify Part B on-disk formatted volumes and labels.
    checks = [
        ("ext4", ["e2fsck", "-fn"]),
        ("fat32", ["fsck.fat", "-n"]),
        ("exfat", ["fsck.exfat", "-n"]),
    ]
    for index, (fs, fsck_cmd) in enumerate(checks):
        vol = output / f"formatted.{fs}"
        subprocess.run(
            [
                "dd", f"if={format_disk}", f"of={vol}",
                "bs=1M", f"skip={1 + 64 * index}", "count=64", "status=none",
            ],
            check=True,
        )
        subprocess.run([*fsck_cmd, str(vol)], check=True)
        if fs == "ext4":
            info = subprocess.check_output(["tune2fs", "-l", str(vol)], text=True)
            assert "Filesystem volume name:   Gultall-Ext4" in info, info
        elif fs == "fat32":
            lbl = subprocess.check_output(["fatlabel", str(vol)], text=True).strip()
            assert lbl == "GULTALL_FAT", lbl
        elif fs == "exfat":
            lbl = subprocess.check_output(["exfatlabel", str(vol)], text=True)
            assert "ExFATLabel!" in lbl, lbl

    print("Linux ext4 permissions, set-ID clearing, and format label ABI qualification passed")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, default=gultall.BUILD / "gultall-system.img")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--accel", choices=("kvm", "tcg"), default="kvm")
    args = parser.parse_args()
    run(args.image, args.output, args.accel)


if __name__ == "__main__":
    main()
