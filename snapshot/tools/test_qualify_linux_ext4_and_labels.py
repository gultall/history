#!/usr/bin/env python3
"""Unit tests for output-directory safety in qualify_linux_ext4_and_labels."""

from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import qualify_linux_ext4_and_labels as qualify


SCRIPT = Path(__file__).resolve().parent / "qualify_linux_ext4_and_labels.py"


class TestQualifyLinuxExt4OutputHandling(unittest.TestCase):
    def test_refuses_populated_directory_and_preserves_files(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            existing = root / "evidence"
            existing.mkdir()
            sentinel = existing / "keep.txt"
            sentinel.write_text("do not erase\n")
            image = existing / "system.img"
            image.write_bytes(b"image-bytes")

            with self.assertRaises(FileExistsError):
                qualify.run(image, existing, "tcg")

            self.assertTrue(existing.is_dir())
            self.assertEqual(sentinel.read_text(), "do not erase\n")
            self.assertEqual(image.read_bytes(), b"image-bytes")

    def test_refuses_symlink_to_populated_directory_and_preserves_target(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target = root / "target"
            target.mkdir()
            sentinel = target / "important.log"
            sentinel.write_text("preserve me\n")
            link = root / "out-link"
            link.symlink_to(target)
            image = root / "system.img"
            image.write_bytes(b"image-bytes")

            proc = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "--image",
                    str(image),
                    "--output",
                    str(link),
                    "--accel",
                    "tcg",
                ],
                capture_output=True,
                text=True,
            )
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("FileExistsError", proc.stderr)
            self.assertTrue(link.is_symlink())
            self.assertEqual(link.resolve(), target.resolve())
            self.assertEqual(sentinel.read_text(), "preserve me\n")

    def test_refuses_dangling_symlink_without_creating_target(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            missing_target = root / "should-not-be-created"
            link = root / "dangling-link"
            link.symlink_to(missing_target)

            with self.assertRaises(FileExistsError):
                qualify.prepare_output_dir(link)

            self.assertTrue(link.is_symlink())
            self.assertFalse(missing_target.exists())

    def test_refuses_existing_regular_file(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            existing_file = root / "not-a-dir"
            existing_file.write_text("file-content\n")

            with self.assertRaises(FileExistsError):
                qualify.prepare_output_dir(existing_file)

            self.assertTrue(existing_file.is_file())
            self.assertEqual(existing_file.read_text(), "file-content\n")

    def test_creates_fresh_nested_directory(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            fresh = root / "nested" / "run"

            created = qualify.prepare_output_dir(fresh)

            self.assertEqual(created, fresh.resolve())
            self.assertTrue(created.is_dir())


if __name__ == "__main__":
    unittest.main()
