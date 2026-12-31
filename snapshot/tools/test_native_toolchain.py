"""Exercise native compiler cache keys and scheduling without compiling LLVM."""

import os
from pathlib import Path
import shutil
import tempfile
import unittest
from unittest.mock import patch

import native_toolchain as llvm
import gultall


class NativeCacheTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.config = self.root / "config"
        self.config.mkdir()
        self.cross = self.config / "cross.cmake"
        self.cross.write_bytes(b"config")
        self.patch = self.config / "fix.patch"
        self.patch.write_bytes(b"patch")
        self.sysroot = self.root / "mlibc/a/sysroot"
        self.sysroot.mkdir(parents=True)
        (self.sysroot / "header.h").write_bytes(b"header")
        (self.sysroot / "libc.so").write_bytes(b"library")
        self.enterContext(patch.object(llvm, "CONFIG", self.config))
        self.enterContext(patch.object(gultall, "BUILD", self.root))
        self.output = self.enterContext(patch.object(llvm.subprocess, "check_output", return_value=b"host"))

    def key(self, root=None):
        return llvm.cache_key(root or self.sysroot, [self.patch])

    def test_content_and_recipe(self):
        key = self.key()
        other = self.root / "mlibc/b/sysroot"
        shutil.copytree(self.sysroot, other)
        with patch.object(llvm, "__file__", "unrelated.py"):
            self.assertEqual(key, self.key(other))
        for path in (other / "header.h", other / "libc.so", self.patch, self.cross):
            original = path.read_bytes()
            path.write_bytes(b"changed")
            self.assertNotEqual(key, self.key(other))
            path.write_bytes(original)
        for name in ("ARCHIVE_SHA256", "TRIPLE", "BUILTINS_OPTIONS", "RUNTIMES_OPTIONS", "TOOLS_OPTIONS"):
            with patch.object(llvm, name, "changed"):
                self.assertNotEqual(key, self.key())
        self.output.return_value = b"updated host"
        self.assertNotEqual(key, self.key())

    def test_cold_build_passes_full_budget_to_each_phase(self):
        work = self.root / "work"
        builtins = work / "builtins/libclang_rt.builtins-x86_64.a"
        builtins.parent.mkdir(parents=True)
        builtins.touch()
        with (patch.object(llvm, "unpack", return_value=work / "src"),
              patch.object(llvm, "command") as command, patch.object(llvm, "install_stage")):
            llvm.build_stage(None, work, self.sysroot, 24, [], work / "stage")
        commands = [call.args[0] for call in command.call_args_list]
        builds = [args[2:5] for args in commands if args[1] == "--build"]
        self.assertEqual(builds, [[work / name, "-j", "24"] for name in ("builtins", "runtimes", "tools")])
        self.assertIn(f"-DGULTALL_LLVM_BUILTINS={builtins}", commands[4])
        self.assertIn(f"-DGULTALL_LLVM_RUNTIMES={work / 'runtimes'}", commands[4])

    def test_reuse_only_for_matching_target(self):
        other = self.root / "mlibc/b/sysroot"
        shutil.copytree(self.sysroot, other)
        stage = self.root / "native-llvm" / self.key() / "stage"
        stage.mkdir(parents=True)
        with patch.object(llvm, "build_stage") as build:
            self.assertEqual(llvm.llvm_stage(other, 1, self.fail), stage)
            build.assert_not_called()
            with patch.object(llvm, "TRIPLE", "x86_64-unknown-other"):
                replacement = llvm.llvm_stage(other, 1, lambda url, digest: "archive")
            build.assert_called_once()
            self.assertNotEqual(stage, replacement)
            self.assertEqual(build.call_args.args[-1], replacement)


class NativeJobsTests(unittest.TestCase):
    @patch.object(gultall, "available_cpus", return_value=24)
    @patch.dict(os.environ, {}, clear=True)
    def test_budget(self, cpus):
        with patch.object(Path, "read_text", side_effect=["MemAvailable: 83886080 kB", "max"]):
            self.assertEqual(gultall.native_jobs(), 24)
        with patch.object(Path, "read_text", side_effect=["MemAvailable: 83886080 kB", str(12 << 30), str(2 << 30)]):
            self.assertEqual(gultall.native_jobs(), 3)
        with patch.object(Path, "read_text", side_effect=OSError):
            self.assertEqual(gultall.native_jobs(), 8)
        for jobs in (1, 12):
            os.environ["GULTALL_BUILD_JOBS"] = str(jobs)
            self.assertEqual(gultall.native_jobs(), jobs)
