"""Exercise the production ACPI adapter path with mocked firmware and ports."""

from pathlib import Path
import subprocess
import tempfile
import unittest


class AcpiAdapterTests(unittest.TestCase):
    def test_thinkpad_debug_output_and_legacy_fallback(self):
        root = Path(__file__).resolve().parents[1]
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            binary = directory / "psr-test"
            headers = Path("acpica/source/include")
            subprocess.run(
                ["tar", "xf", root / "vendor/acpica/acpica-2627fcce.tar.gz", "-C", directory,
                 headers],
                check=True,
            )
            subprocess.run(
                ["clang", "-O2", "-ffunction-sections", "-fdata-sections", "-Wl,--gc-sections",
                 "-fsanitize=undefined", "-fno-sanitize-recover=undefined", "-I",
                 directory / headers, root / "tools/acpi_psr_test.c", "-o", binary],
                check=True,
            )
            subprocess.run([binary], check=True)
