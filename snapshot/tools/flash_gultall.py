#!/usr/bin/env python3
"""Build and flash normal Gultall to an explicitly confirmed, unused Linux USB disk."""
import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import struct
import subprocess
import sys
import tempfile

import disk_layout
import gultall

SECTOR = 512
OFFSET = 1024 * 1024
VOLUME_SIZE = 64 * 1024 * 1024
IMAGE_SIZE = OFFSET + VOLUME_SIZE
IMAGE = gultall.SYSTEM_IMAGE


def usb_image(volume, output, system=None, *, disk_id=None):
    """Wrap the existing FAT32 volume in an MBR EFI System Partition (type EF).

    UEFI removable boot uses EFI/BOOT/BOOTX64.EFI in this partition. The normal
    QEMU volume stays unchanged. Only the FAT BPB hidden-sector field is adjusted.
    An optional native system volume follows the ESP as the second partition.
    """
    if volume.stat().st_size != VOLUME_SIZE:
        raise ValueError("unexpected FAT volume size")
    with volume.open("rb") as source:
        boot = source.read(SECTOR)
        if boot[510:512] != b"\x55\xaa" or struct.unpack_from("<H", boot, 11)[0] != SECTOR or boot[82:90] != b"FAT32   ":
            raise ValueError("expected a 512-byte-sector FAT32 boot volume")
        source.seek(0)
        # Publish only a complete wrapper, so a failed build cannot look flashable.
        with tempfile.NamedTemporaryFile(dir=output.parent, delete=False) as image:
            temporary = Path(image.name)
            try:
                mbr = bytearray(SECTOR)
                if disk_id is None:
                    mbr[440:444] = os.urandom(4)
                else:
                    if not 0 < disk_id < 1 << 32:
                        raise ValueError("disk ID must be a nonzero u32")
                    struct.pack_into("<I", mbr, 440, disk_id)
                struct.pack_into("<B3sB3sII", mbr, 446, 0, b"\xfe\xff\xff", 0xef,
                                 b"\xfe\xff\xff", OFFSET // SECTOR, VOLUME_SIZE // SECTOR)
                if system is not None:
                    system_size = system.stat().st_size
                    if not system_size or system_size % SECTOR:
                        raise ValueError("unaligned system volume")
                    struct.pack_into("<B3sB3sII", mbr, 462, 0, b"\xfe\xff\xff", 0x83,
                                     b"\xfe\xff\xff", IMAGE_SIZE // SECTOR, system_size // SECTOR)
                mbr[510:512] = b"\x55\xaa"
                image.write(mbr)
                image.seek(OFFSET)
                shutil.copyfileobj(source, image)
                if system is not None:
                    with system.open("rb") as native:
                        shutil.copyfileobj(native, image)
                # FAT32 has a backup boot sector; keep its BPB consistent too.
                backup = struct.unpack_from("<H", boot, 50)[0]
                if backup == 0 or backup >= struct.unpack_from("<H", boot, 14)[0]:
                    raise ValueError("invalid FAT32 backup boot sector")
                for sector in [0, backup]:
                    image.seek(OFFSET + sector * SECTOR + 28)
                    image.write(struct.pack("<I", OFFSET // SECTOR))
                image.flush()
                os.fsync(image.fileno())
                os.replace(temporary, output)
            finally:
                temporary.unlink(missing_ok=True)
    return output


def validate_disk(disk):
    """Fail closed on non-USB, partitions, mounted/swap, or mapped consumers."""
    if disk["type"] != "disk" or disk["tran"] != "usb":
        raise ValueError("target must be a whole USB disk, not a partition or internal disk")
    if disk["ro"] or disk["log-sec"] != SECTOR or disk["size"] < IMAGE_SIZE:
        raise ValueError("target must be writable, use 512-byte logical sectors, and hold 65 MiB")
    def unused(node):
        if any(node.get("mountpoints") or []):
            raise ValueError(f"unmount/deactivate all target filesystems and swap first: {node['name']}")
        for child in node.get("children", []):
            if child["type"] != "part":
                raise ValueError(f"target has an active mapped consumer: {child['name']}")
            unused(child)
    unused(disk)
    return disk


def inspect(device):
    device = device.resolve(strict=True)
    info = device.stat()
    if not stat.S_ISBLK(info.st_mode):
        raise ValueError("target is not a block device")
    data = json.loads(subprocess.check_output([
        "lsblk", "--json", "--bytes", "--paths", "--output",
        "NAME,TYPE,TRAN,SIZE,RO,LOG-SEC,MOUNTPOINTS,MODEL,SERIAL", "--", str(device)], text=True))
    if len(data["blockdevices"]) != 1:
        raise ValueError("ambiguous disk inventory")
    disk = validate_disk(data["blockdevices"][0])
    if disk["name"] != str(device):
        raise ValueError("disk inventory does not match requested device")
    return device, info.st_rdev, disk


def write_all(fd, data, offset):
    while data:
        count = os.pwrite(fd, data, offset)
        if count <= 0:
            raise OSError("short device write")
        offset += count
        data = data[count:]


def prepared_image(image):
    """Return image size and GPT metadata, or size and None for legacy media."""
    info = os.fstat(image.fileno())
    if not stat.S_ISREG(info.st_mode):
        raise ValueError("prepared USB image must be a regular file")
    mbr = image.read(SECTOR)
    if len(mbr) == SECTOR and mbr[450] == 0xee:
        layout = disk_layout.read_layout(image)
        disk_layout.system_partitions(layout)
        if len(layout.parts) != 3:
            raise ValueError("USB GPT image must contain EFI, system and data partitions")
        return info.st_size, layout
    if len(mbr) != SECTOR or mbr[510:] != b"\x55\xaa" or any(mbr[478:510]):
        raise ValueError("invalid Gultall USB partition table")
    kind, start, count = struct.unpack_from("<B3xII", mbr, 450)
    if (kind, start, count) != (0xef, OFFSET // SECTOR, VOLUME_SIZE // SECTOR):
        raise ValueError("invalid Gultall USB EFI partition")
    size = IMAGE_SIZE
    if any(mbr[462:478]):
        kind, start, count = struct.unpack_from("<B3xII", mbr, 466)
        if kind != 0x83 or start != IMAGE_SIZE // SECTOR or count == 0:
            raise ValueError("invalid Gultall USB system partition")
        size += count * SECTOR
    if info.st_size != size:
        raise ValueError(f"USB image length is {info.st_size} bytes; partition layout requires {size}")
    image.seek(0)
    return size, None


def flash(device, image_path=None):
    image_path = IMAGE if image_path is None else image_path
    device, identity, disk = inspect(device)
    # Open the image before confirmation and retain this descriptor throughout.
    with image_path.open("rb") as image:
        image_size, layout = prepared_image(image)
        if disk["size"] < image_size:
            raise ValueError(f"target holds {disk['size']} bytes; image requires {image_size}")
        expected = hashlib.file_digest(image, "sha256").hexdigest()
        image.seek(0)
        print(f"Target: {device}\nModel: {disk['model']}  Serial: {disk['serial']}\n"
              f"Size: {disk['size']} bytes\nImage: {image_path}\nSHA-256: {expected}")
        print("ALL partitions and files on this disk will be lost. This is not a secure data wipe.")
        if input(f"Type ERASE {device} to continue: ") != f"ERASE {device}":
            raise ValueError("cancelled; disk unchanged")
        # Revalidate after the prompt. O_EXCL asks the kernel to refuse an in-use
        # disk (including mounted partitions), beyond the lsblk preflight check.
        if inspect(device) != (device, identity, disk):
            raise ValueError("device or usage changed during confirmation; retry")
        fd = os.open(device, os.O_RDWR | os.O_EXCL | os.O_NOFOLLOW)
        try:
            opened = os.fstat(fd)
            if not stat.S_ISBLK(opened.st_mode) or opened.st_rdev != identity:
                raise ValueError("device identity changed")
            if inspect(device) != (device, identity, disk):
                raise ValueError("device or usage changed while opening; retry")
            size = struct.unpack("Q", fcntl.ioctl(fd, 0x80081272, bytes(8)))[0]  # BLKGETSIZE64
            if size != disk["size"]:
                raise ValueError("device capacity changed")
            print("Writing USB image…", flush=True)
            # The physical disk can be larger than the prepared image. Move
            # the backup to the physical end and regenerate the primary CRC.
            prefix, suffix = layout.tables(size // SECTOR) if layout else (b"", b"")
            backup_offset = image_size - len(suffix)
            relocated = layout and size != image_size
            # Remove stale partition metadata at the physical disk end.
            write_all(fd, bytes(OFFSET), size - OFFSET)
            chunk_size = 1024 * 1024
            source_hash = hashlib.sha256()
            written_hash = hashlib.sha256()
            for offset in range(0, image_size, chunk_size):
                length = min(chunk_size, image_size - offset)
                data = image.read(length)
                if len(data) != length:
                    raise OSError("short USB image read")
                source_hash.update(data)
                if layout:
                    if offset == 0:
                        data = prefix + data[len(prefix):]
                    if relocated and offset + length > backup_offset:
                        keep = max(0, backup_offset - offset)
                        start = max(backup_offset, offset)
                        new_backup_offset = size - len(suffix)
                        gap = min(length - keep, max(0, new_backup_offset - start))
                        start += gap
                        at = max(0, start - new_backup_offset)
                        data = data[:keep] + bytes(gap) + suffix[at:at + length - keep - gap]
                write_all(fd, data, offset)
                written_hash.update(data)
            if source_hash.hexdigest() != expected:
                raise OSError("USB image changed after confirmation")
            if relocated:
                write_all(fd, suffix, size - len(suffix))
            os.fsync(fd)
            fcntl.ioctl(fd, 0x1261)  # BLKFLSBUF: flush/invalidate host block cache before readback
            digest = hashlib.sha256()
            for offset in range(0, image_size, chunk_size):
                length = min(chunk_size, image_size - offset)
                data = os.pread(fd, length, offset)
                if len(data) != length:
                    raise OSError("short device readback")
                digest.update(data)
            if (digest.digest() != written_hash.digest() or
                    (relocated and os.pread(fd, len(suffix), size - len(suffix)) != suffix)):
                raise OSError("USB readback verification failed")
            fcntl.ioctl(fd, 0x125f)  # BLKRRPART: notify Linux about the new EFI partition
        finally:
            os.close(fd)
    print(f"Verified and synced {device}. Safely eject it, then select UEFI USB boot on the ThinkPad.")
    print("The USB boot menu waits 5 seconds. Report the last BOOT stage or FATAL message if startup stops.")
    print("The image is unsigned; firmware must permit it.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("device", type=Path, help="whole USB disk, e.g. /dev/sdX or /dev/disk/by-id/usb-…")
    parser.add_argument("--write", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--image", type=Path, help="flash this prepared USB image instead of rebuilding")
    args = parser.parse_args()
    if args.write:
        if os.geteuid() != 0:
            raise ValueError("writing requires root")
        flash(args.device, args.image)
    else:
        inspect(args.device)  # Reject invalid targets before spending time building.
        if args.image is None:
            gultall.build(system=True)
        command = [sys.executable, str(Path(__file__).resolve()), "--write", str(args.device.resolve())]
        if args.image is not None:
            command += ["--image", str(args.image.resolve(strict=True))]
        if os.geteuid() != 0:
            command.insert(0, "sudo")
        subprocess.run(command, check=True)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, subprocess.CalledProcessError, EOFError, KeyboardInterrupt) as error:
        sys.exit(f"Flash failed: {error}. If writing had started, the USB disk may be incomplete.")
