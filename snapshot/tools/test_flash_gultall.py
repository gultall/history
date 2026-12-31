"""Flash preflight and image-layout regressions; never open a physical disk."""
import copy
import os
from pathlib import Path
import stat
import struct
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
from uuid import uuid4

import disk_layout

import flash_gultall as flash


def disk():
    return {"name": "/dev/sdz", "type": "disk", "tran": "usb", "size": 8 * 1024**3,
            "ro": False, "log-sec": 512, "mountpoints": [None], "model": "Test USB",
            "serial": "test-only", "children": [
                {"name": "/dev/sdz1", "type": "part", "mountpoints": [None]}]}


def volume(path):
    boot = bytearray(512)
    struct.pack_into("<H", boot, 11, 512)
    struct.pack_into("<H", boot, 14, 32)
    struct.pack_into("<H", boot, 50, 6)
    boot[82:90] = b"FAT32   "
    boot[510:512] = b"\x55\xaa"
    with path.open("wb") as stream:
        stream.truncate(flash.VOLUME_SIZE)
        stream.write(boot)
        stream.seek(6 * 512)
        stream.write(boot)
        stream.seek(8192)
        stream.write(b"payload-marker")


class FlashTests(unittest.TestCase):
    def test_default_flash_uses_standard_system_build(self):
        self.assertEqual(flash.IMAGE, flash.gultall.SYSTEM_IMAGE)
        with patch("sys.argv", ["flash_gultall.py", "/dev/sdz"]), \
                patch.object(flash, "inspect"), patch.object(flash.gultall, "build") as build, \
                patch.object(flash.subprocess, "run") as invoke:
            flash.main()
            build.assert_called_once_with(system=True)
            self.assertNotIn("--image", invoke.call_args.args[0])

    def test_refuses_unsafe_targets(self):
        for field, value in [("type", "part"), ("tran", "nvme"), ("tran", None),
                             ("ro", True), ("size", 1024), ("log-sec", 4096),
                             ("mountpoints", ["/"]), ("mountpoints", ["[SWAP]"])]:
            target = disk()
            target[field] = value
            with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                flash.validate_disk(target)
        for update in [{"mountpoints": ["/run/media/usb"]}, {"mountpoints": ["[SWAP]"]},
                       {"children": [{"type": "crypt", "name": "/dev/mapper/test"}]}]:
            target = disk()
            target["children"][0].update(update)
            with self.subTest(update=update), self.assertRaises(ValueError):
                flash.validate_disk(target)
        self.assertEqual(flash.validate_disk(disk()), disk())

    def test_partition_and_both_fat_boot_sectors(self):
        with tempfile.TemporaryDirectory() as directory:
            source, output = [Path(directory) / name for name in ["volume.img", "usb.img"]]
            volume(source)
            flash.usb_image(source, output)
            self.assertEqual(output.stat().st_size, flash.IMAGE_SIZE)
            with output.open("rb") as image:
                mbr = image.read(512)
                self.assertEqual(mbr[510:], b"\x55\xaa")
                active, _, kind, _, start, count = struct.unpack_from("<B3sB3sII", mbr, 446)
                self.assertEqual((active, kind, start, count), (0, 0xef, 2048, 131072))
                self.assertEqual(mbr[462:510], bytes(48))  # No unexpected partitions.
                for sector in [0, 6]:
                    image.seek(flash.OFFSET + sector * 512 + 28)
                    self.assertEqual(struct.unpack("<I", image.read(4))[0], 2048)
                image.seek(flash.OFFSET + 8192)
                self.assertEqual(image.read(14), b"payload-marker")
            with source.open("rb") as image:
                image.seek(28)
                self.assertEqual(image.read(4), bytes(4))  # Original QEMU volume stays untouched.
            # A failed wrapper must preserve the previous complete published image.
            with source.open("r+b") as image:
                image.seek(50)
                image.write(bytes(2))
            with self.assertRaises(ValueError):
                flash.usb_image(source, output)
            self.assertEqual(output.stat().st_size, flash.IMAGE_SIZE)
            self.assertEqual(sorted(p.name for p in Path(directory).iterdir()), ["usb.img", "volume.img"])

    def test_cancel_and_changed_device_never_open_disk_for_write(self):
        with tempfile.TemporaryDirectory() as directory:
            image = Path(directory) / "usb.img"
            source = image.with_name("esp.img")
            volume(source)
            flash.usb_image(source, image)
            target = (Path("/dev/sdz"), 123, disk())
            for answer in ["no", "ERASE /dev/sdz"]:
                replacement = copy.deepcopy(target)
                replacement[2]["serial"] = "different-drive"
                with patch.object(flash, "IMAGE", image), patch.object(flash, "inspect", side_effect=[target, replacement]), \
                     patch("builtins.input", return_value=answer), patch("builtins.print"), patch.object(flash.os, "open") as write_open:
                    with self.assertRaisesRegex(ValueError, "cancelled|changed during confirmation"):
                        flash.flash(target[0])
                    write_open.assert_not_called()

    def test_explicit_image_uses_selected_artifact_before_disk_open(self):
        with tempfile.TemporaryDirectory() as directory:
            image = Path(directory) / "selected.img"
            image.write_bytes(b"incomplete")
            target = (Path("/dev/sdz"), 123, disk())
            with patch.object(flash, "inspect", return_value=target), patch.object(flash.os, "open") as write_open:
                with self.assertRaises(ValueError):
                    flash.flash(target[0], image)
                write_open.assert_not_called()

    def test_system_image_requires_full_partition_and_target_capacity(self):
        with tempfile.TemporaryDirectory() as directory:
            source, native, image = [Path(directory) / name for name in ("esp", "ext4", "system")]
            volume(source)
            native.write_bytes(bytes(flash.SECTOR))
            flash.usb_image(source, image, native)
            target = disk()
            target["size"] = flash.IMAGE_SIZE
            with patch.object(flash, "inspect", return_value=(Path(target["name"]), 123, target)), \
                 patch("builtins.input") as confirm, patch.object(flash.os, "open") as write_open:
                with self.assertRaisesRegex(ValueError, "image requires"):
                    flash.flash(Path(target["name"]), image)
                with image.open("r+b") as stream:
                    stream.truncate(flash.IMAGE_SIZE)
                with self.assertRaisesRegex(ValueError, "partition layout requires"):
                    flash.flash(Path(target["name"]), image)
                confirm.assert_not_called()
                write_open.assert_not_called()

    def test_flash_writes_and_verifies_complete_prepared_images(self):
        with tempfile.TemporaryDirectory() as directory:
            source, native, image, backing = [
                Path(directory) / name for name in ("esp", "ext4", "prepared", "device")]
            volume(source)
            native.write_bytes(bytes(flash.SECTOR) + b"tail".rjust(flash.SECTOR, b"\0"))
            for system, corrupt, short in [(None, False, False), (native, False, False),
                                           (native, True, False), (native, False, True)]:
                with self.subTest(system=bool(system), corrupt=corrupt, short=short):
                    flash.usb_image(source, image, system)
                    size = image.stat().st_size
                    target = disk()
                    target["size"] = size
                    device = Path(target["name"])
                    with backing.open("w+b") as stream:
                        stream.truncate(size)
                        device_fd = stream.fileno()
                        fstat = os.fstat
                        pread = os.pread

                        def device_stat(fd):
                            if fd == device_fd:
                                return SimpleNamespace(st_mode=stat.S_IFBLK, st_rdev=123)
                            return fstat(fd)

                        def ioctl(fd, operation, *args):
                            self.assertEqual(fd, device_fd)
                            if operation == 0x80081272:  # BLKGETSIZE64
                                return struct.pack("Q", size)
                            self.assertIn(operation, (0x1261, 0x125f))

                        def readback(fd, length, offset):
                            data = pread(fd, length, offset)
                            if offset >= flash.IMAGE_SIZE:
                                if corrupt:
                                    return data[:-1] + bytes([data[-1] ^ 1])
                                if short:
                                    return data[:-1]
                            return data

                        with patch.object(flash, "inspect", return_value=(device, 123, target)), \
                             patch.object(flash.os, "open", return_value=device_fd), \
                             patch.object(flash.os, "close") as device_close, \
                             patch.object(flash.os, "fstat", side_effect=device_stat), \
                             patch.object(flash.fcntl, "ioctl", side_effect=ioctl) as device_ioctl, \
                             patch.object(flash.os, "pread", side_effect=readback), \
                             patch("builtins.input", return_value=f"ERASE {device}"), patch("builtins.print"):
                            if corrupt or short:
                                message = "readback verification failed" if corrupt else "short device readback"
                                with self.assertRaisesRegex(OSError, message):
                                    flash.flash(device, image)
                            else:
                                flash.flash(device, image)
                        device_close.assert_called_once_with(device_fd)
                        operations = [call.args[1] for call in device_ioctl.call_args_list]
                        self.assertEqual(operations, [0x80081272, 0x1261] + ([] if corrupt or short else [0x125f]))
                        self.assertEqual(backing.stat().st_size, size)
                        with image.open("rb") as expected:
                            while chunk := expected.read(flash.OFFSET):
                                self.assertTrue(stream.read(len(chunk)) == chunk)

    def test_gpt_flash_moves_and_verifies_backup_on_larger_media(self):
        with tempfile.TemporaryDirectory() as directory:
            esp, native, image, backing = [
                Path(directory) / name for name in ("esp", "ext4", "prepared", "device")]
            volume(esp)
            native.write_bytes(b"native".ljust(512, b"\0"))
            disk_layout.create_image(image, uuid4(), [
                (disk_layout.ESP, uuid4(), "Gultall EFI", esp),
                (disk_layout.LINUX, uuid4(), "Gultall system", native),
                (disk_layout.LINUX, uuid4(), "Gultall data", native),
            ])
            with image.open("rb") as source:
                layout = disk_layout.read_layout(source)

            for extra in (512, 4 * flash.OFFSET):
                with self.subTest(extra=extra), backing.open("w+b") as stream:
                    size = image.stat().st_size + extra
                    stream.truncate(size)
                    device_fd = stream.fileno()
                    target = disk()
                    target["size"] = size
                    device = Path(target["name"])
                    real_fstat = os.fstat

                    def device_stat(fd):
                        if fd == device_fd:
                            return SimpleNamespace(st_mode=stat.S_IFBLK, st_rdev=123)
                        return real_fstat(fd)

                    def ioctl(fd, operation, *args):
                        self.assertEqual(fd, device_fd)
                        if operation == 0x80081272:
                            return struct.pack("Q", size)
                        self.assertIn(operation, (0x1261, 0x125f))

                    with patch.object(flash, "inspect", return_value=(device, 123, target)), \
                         patch.object(flash.os, "open", return_value=device_fd), \
                         patch.object(flash.os, "close"), \
                         patch.object(flash.os, "fstat", side_effect=device_stat), \
                         patch.object(flash.fcntl, "ioctl", side_effect=ioctl), \
                         patch("builtins.input", return_value=f"ERASE {device}"), patch("builtins.print"):
                        flash.flash(device, image)
                    self.assertEqual(disk_layout.read_layout(stream), layout)
                    for part in layout.parts[1:]:
                        stream.seek(part.first * 512)
                        self.assertEqual(stream.read(512), native.read_bytes())

            with image.open("r+b") as stream:
                stream.seek(-1, os.SEEK_END)
                stream.write(b"x")
                stream.seek(0)
                with self.assertRaisesRegex(ValueError, "inconsistent GPT"):
                    flash.prepared_image(stream)

    def test_partial_writes_and_device_failure(self):
        offsets = []
        def partial(fd, data, offset):
            offsets.append(offset)
            return min(len(data), 3)
        with patch.object(flash.os, "pwrite", side_effect=partial):
            flash.write_all(123, b"abcdefgh", 100)
        self.assertEqual(offsets, [100, 103, 106])
        with patch.object(flash.os, "pwrite", return_value=0), self.assertRaises(OSError):
            flash.write_all(123, b"data", 0)
        with patch.object(flash.os, "pwrite", side_effect=OSError("removed USB")), self.assertRaises(OSError):
            flash.write_all(123, b"data", 0)


if __name__ == "__main__":
    unittest.main()
