"""Compile/run focused tests against the production consumer's pure logic."""
from pathlib import Path
import os
import subprocess
import tempfile
import unittest


class ConsumerTests(unittest.TestCase):
    def test_layout_and_report_validation(self):
        self.run_consumer_test("keyboard_consumer_test.c")

    def test_foreground_report_boundary(self):
        self.run_consumer_test("shell_foreground_test.c")

    def test_allocation_failure_then_loss(self):
        self.run_consumer_test("keyboard_failure_test.c")

    def test_boundary_held_repeat_and_independent_sources(self):
        self.run_consumer_test("seat_suppression_test.c")

    def run_consumer_test(self, source):
        root = Path(__file__).resolve().parents[1]
        with tempfile.TemporaryDirectory() as tmp:
            binary = Path(tmp) / 'consumer-test'
            subprocess.run(['clang', '-std=c11', '-Wall', '-Wextra', '-Werror',
                            '-fno-builtin', '-fsanitize=undefined,address', '-g',
                            str(root/'tools'/source), '-o', str(binary)],
                           check=True)
            subprocess.run([str(binary)], check=True,
                           env={**os.environ, "ASAN_OPTIONS": "detect_leaks=0",
                                "UBSAN_OPTIONS": "halt_on_error=1"})
