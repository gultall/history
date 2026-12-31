"""Exercise actual tool dependencies and cache invalidation on small targets."""

from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from build_cache import PayloadBuild, write_changed


@unittest.skipUnless(all(shutil.which(tool) for tool in ("clang", "ld.lld", "rustc")),
                     "requires the Gultall compiler tools")
class BuildCacheTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.build = self.root / "build"
        self.build.mkdir()
        self.calls = []

    def run_tool(self, args):
        self.calls.append(args[0])
        subprocess.run(args, cwd=self.root, check=True, capture_output=True)

    def write(self, path, contents):
        path = self.root / path
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_text(contents)

    def test_header_search_link_and_failed_rebuild(self):
        self.write("payloads/main.c", '#include "value.h"\nint answer(void) { return VALUE; }\n')
        self.write("include/value.h", '#include "nested.h"\n')
        self.write("include/nested.h", '#define VALUE 1\n')
        compile = ["clang", "-target", "x86_64-none-elf", "-c", "payloads/main.c",
                   "-I", "include", "-o", self.build / "main.o"]
        link = ["ld.lld", "-r", "-o", self.build / "main.elf", self.build / "main.o"]

        def build():
            invocation = PayloadBuild(self.root, self.build, self.run_tool)
            invocation.execute(compile)
            invocation.execute(link)
            return (self.build / "main.elf").read_bytes()

        with patch.dict("os.environ", CODEX_TOOL_CALL_ID="first"):
            original = build()
        with patch.dict("os.environ", CODEX_TOOL_CALL_ID="second"):
            self.assertEqual(build(), original)
        self.assertEqual(self.calls, ["clang", "ld.lld"])
        self.write("include/nested.h", "#define VALUE 2\n")
        changed = build()
        self.assertNotEqual(changed, original)
        self.write("payloads/value.h", "#define VALUE 3\n")
        self.assertNotEqual(build(), changed)
        self.assertEqual(self.calls, ["clang", "ld.lld"] * 3)
        self.write("payloads/value.h", "#error invalid\n")
        with self.assertRaises(subprocess.CalledProcessError):
            build()
        self.assertFalse((self.build / "main.o.build.json").exists())
        (self.root / "payloads/value.h").unlink()
        self.assertEqual(build(), changed)
        self.assertEqual(self.calls[-3:], ["clang", "clang", "ld.lld"])

    def test_rust_paths_and_explicit_externs(self):
        self.write("lib.rs", 'pub fn value() -> u8 { 1 }\n')
        self.write("app.rs", """
#[path = "side module.rs"]
mod side;
pub fn value() -> u8 { testlib::value() + side::VALUE[0] }
""")
        self.write("side module.rs", 'pub const VALUE: &[u8] = include_bytes!("asset");')
        self.write("asset", "1")
        lib = self.build / "libtestlib.rlib"
        app = self.build / "libapp.rlib"

        def build():
            invocation = PayloadBuild(self.root, self.build, self.run_tool)
            invocation.execute(["rustc", "--crate-type=rlib", "--crate-name=testlib",
                                "lib.rs", "-o", lib])
            invocation.execute(["rustc", "--crate-type=rlib", "--edition=2024",
                                "--extern", f"testlib={lib}", "app.rs", "-o", app])
            return app.read_bytes()

        with patch.dict("os.environ", CODEX_TOOL_CALL_ID="first"):
            original = build()
        with patch.dict("os.environ", CODEX_TOOL_CALL_ID="second"):
            self.assertEqual(build(), original)
        self.assertEqual(self.calls, ["rustc", "rustc"])
        self.write("asset", "2")
        self.assertNotEqual(build(), original)
        self.assertEqual(len(self.calls), 3)
        self.write("lib.rs", 'pub fn value() -> u8 { 3 }\n')
        build()
        self.assertEqual(len(self.calls), 5)
        app.unlink()
        build()
        self.assertEqual(len(self.calls), 6)

    def test_stable_generated_input(self):
        path = self.build / "input"
        write_changed(path, b"first")
        prior = path.stat()
        write_changed(path, b"first")
        self.assertEqual(prior.st_mtime_ns, path.stat().st_mtime_ns)
        write_changed(path, b"second")
        self.assertEqual(path.read_bytes(), b"second")


if __name__ == "__main__":
    unittest.main()
