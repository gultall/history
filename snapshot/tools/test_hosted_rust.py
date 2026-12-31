"""Exercise hosted Rust artifact tracking without rebuilding the standard library."""

from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import hosted_rust as rust
from build_cache import file_state


class HostedRustTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.libs = self.root / "installed"
        ports = patch.multiple(rust, WORK=self.root, LIBS=self.libs)
        ports.start()
        self.addCleanup(ports.stop)

    def test_current_graph_reuse_and_repair(self):
        std = self.root / "libstd.rlib"
        std.write_bytes(b"std")
        core = self.root / "libcore-old.rlib"
        core.write_bytes(b"core")
        rust.install([std, core])
        installed = self.libs / std.name
        original = file_state(installed)
        rust.install([std, core])
        self.assertEqual(file_state(installed), original)
        (self.libs / core.name).unlink()
        installed.write_bytes(b"bad")
        rust.install([std, core])
        self.assertEqual(installed.read_bytes(), b"std")
        self.assertEqual((self.libs / core.name).read_bytes(), b"core")
        new = self.root / "libcore-new.rlib"
        new.write_bytes(b"new")
        rust.install([std, new])
        self.assertFalse((self.libs / core.name).exists())
        self.assertEqual((self.libs / new.name).read_bytes(), b"new")

    def test_program_inputs_output_and_failed_link(self):
        self.libs.mkdir()
        (self.root / "lib").mkdir()
        compiler = self.root / "rustc"
        source = self.root / "main.rs"
        output = self.root / "probe"
        module = self.root / "module.rs"
        syscall = self.root / "syscall.rlib"
        manual = self.root / "manual.o"
        inputs = [source, module, syscall, manual, compiler, self.root / "lib/crt1.o", self.root / "lib/libc.a",
                  self.libs / "libstd.rlib"]
        for path in inputs:
            path.write_bytes(b"initial")

        def build():
            rust.compile_program(compiler, self.root, source, output, cached=True,
                                 syscall=syscall, objects=(manual,))

        def link(*args, **kwargs):
            output.write_bytes(b"linked")
            depfile = Path(args[0][-1].split("dep-info=")[1])
            depfile.write_text(f"probe: {source} {module}\n")

        with patch.object(subprocess, "run", side_effect=link) as run:
            build()
            (self.root / "version.jsonc").touch()
            build()
            self.assertEqual(run.call_count, 1)
            for count, path in enumerate([*inputs, output], start=2):
                path.write_bytes(b"changed")
                build()
                build()
                self.assertEqual(run.call_count, count)
            source.write_bytes(b"unbuildable")
            run.side_effect = subprocess.CalledProcessError(1, "rustc")
            with self.assertRaises(subprocess.CalledProcessError):
                build()
            self.assertFalse((self.root / "probe.json").exists())
