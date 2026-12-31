"""Unit tests for M46c trace validators and Linux VM benchmark log handling."""
from pathlib import Path
import unittest

import bench_m46c_vm
import qualify_m46c


def _ui_sample():
    return "\n".join([
        "M46C MAP root=1000 mount=1 inode=70 offset=1000 pa=a000 clean=true write=false va=40000",
        "M46C MAP root=2000 mount=1 inode=70 offset=1000 pa=a000 clean=true write=false va=40000",
        "M46C MAP root=3000 mount=1 inode=70 offset=1000 pa=a000 clean=true write=false va=40000",
        "M46C MAP root=1000 mount=1 inode=182 offset=1000 pa=b000 clean=true write=false va=300000",
        "M46C MAP root=2000 mount=1 inode=182 offset=1000 pa=b000 clean=true write=false va=310000",
        "M46C MAP root=3000 mount=1 inode=182 offset=1000 pa=b000 clean=true write=false va=320000",
        "M46C MAP root=1000 mount=1 inode=182 offset=2000 pa=c000 clean=true write=false va=301000",
        "M46C MAP root=2000 mount=1 inode=182 offset=2000 pa=c000 clean=true write=false va=311000",
        "M46C MAP root=1000 mount=1 inode=182 offset=3000 pa=d1000 clean=false write=true va=302000",
        "M46C MAP root=2000 mount=1 inode=182 offset=3000 pa=d2000 clean=false write=true va=312000",
        "M46C MAP root=3000 mount=1 inode=182 offset=3000 pa=d3000 clean=false write=true va=322000",
    ])


def _full_trace(after_ui_refault=True):
    lines = [
        _ui_sample(),
        "M46C MAP root=4000 mount=121 inode=30 offset=3000 pa=e000 clean=true write=false va=a00000",
        "M46C MAP root=5000 mount=121 inode=30 offset=3000 pa=e000 clean=true write=false va=a00000",
        "M46C OLD PRIMED",
        "M46C REVOKED root=1000 leaves=2 remote=0",
        "M46C EVICT root=1000 va=300000 pa=b000",
        "M46C EVICT root=1000 va=301000 pa=c000",
        "M46C REVOKED root=2000 leaves=2 remote=0",
        "M46C EVICT root=2000 va=310000 pa=b000",
        "M46C LAST mount=1 inode=182 offset=2000 pa=c000",
        "M46C EVICT root=2000 va=311000 pa=c000",
        "M46C REVOKED root=3000 leaves=1 remote=0",
        "M46C LAST mount=1 inode=182 offset=1000 pa=b000",
        "M46C EVICT root=3000 va=320000 pa=b000",
        "M46C REVOKED root=4000 leaves=1 remote=1",
        "M46C EVICT root=4000 va=a00000 pa=e000",
        "M46C REVOKED root=5000 leaves=1 remote=0",
        "M46C LAST mount=121 inode=30 offset=3000 pa=e000",
        "M46C EVICT root=5000 va=a00000 pa=e000",
        "M46C RECLAIM mount=1 inode=182 ui_leaves=5 ui_frames=2 probe_leaves=2 probe_frames=1",
        "M46C MAP root=6000 mount=121 inode=31 offset=3000 pa=f000 clean=true write=false va=a00000",
        "M46C LAST mount=121 inode=31 offset=3000 pa=f000",
        "M46C MAP root=4000 mount=121 inode=30 offset=3000 pa=10000 clean=true write=false va=a00000",
        "M46C MAP root=5000 mount=121 inode=30 offset=3000 pa=10000 clean=true write=false va=a00000",
        "M46C LAST mount=121 inode=30 offset=3000 pa=10000",
    ]
    if after_ui_refault:
        lines.append(
            "M46C MAP root=1000 mount=1 inode=182 offset=1000 pa=11000 clean=true write=false va=300000"
        )
    return "\n".join(lines)


class QualifyM46cTests(unittest.TestCase):
    def test_accepts_valid_ui_sharing_replacement_and_refault(self):
        sample = _ui_sample()
        self.assertEqual(qualify_m46c.discover_ui_mount(sample, 70, 182), 1)
        stats = qualify_m46c.check_ui(sample, 1, 182)
        self.assertEqual(stats["roots"], 3)
        self.assertEqual(stats["shared_leaves"], 5)
        self.assertEqual(stats["clean_frames"], 2)
        self.assertEqual(stats["shared_offsets"], 2)
        self.assertEqual(stats["private_frames"], 3)
        trace = _full_trace(after_ui_refault=True)
        qualify_m46c.check_replacement(trace, 30, 31, 0x3000)
        self.assertEqual(qualify_m46c.check_ui_refault(trace, 1, 182), 1)

    def test_rejects_different_mount_with_same_inode(self):
        # Previous check_ui ignored mount and counted an unrelated volume's inode.
        sample = _ui_sample().replace(
            "M46C MAP root=3000 mount=1 inode=182 offset=1000 pa=b000 clean=true write=false va=320000",
            "M46C MAP root=3000 mount=121 inode=182 offset=1000 pa=b000 clean=true write=false va=320000",
        )
        with self.assertRaises(AssertionError):
            qualify_m46c.check_ui(sample, 1, 182)

    def test_rejects_historical_evicted_ui_mapping_in_sample(self):
        # Previous check_ui counted historical mappings even after eviction.
        sample = _ui_sample() + "\nM46C EVICT root=3000 va=320000 pa=b000"
        with self.assertRaises(AssertionError):
            qualify_m46c.check_ui(sample, 1, 182)

    def test_rejects_distinct_clean_frames_for_same_offset_across_roots(self):
        # Previous check_ui only checked per-(root, offset) uniqueness and
        # len(frames) < len(clean), accepting unshared clean frames for one root.
        sample = _ui_sample().replace(
            "M46C MAP root=3000 mount=1 inode=182 offset=1000 pa=b000 clean=true write=false va=320000",
            "M46C MAP root=3000 mount=1 inode=182 offset=1000 pa=b9000 clean=true write=false va=320000",
        )
        with self.assertRaises(AssertionError):
            qualify_m46c.check_ui(sample, 1, 182)

    def test_rejects_missing_ui_refault_after_eviction(self):
        trace = _full_trace(after_ui_refault=False)
        with self.assertRaises(AssertionError):
            qualify_m46c.check_ui_refault(trace, 1, 182)

    def test_rejects_ui_refault_with_mismatched_offset(self):
        trace = _full_trace(after_ui_refault=False) + (
            "\nM46C MAP root=1000 mount=1 inode=182 offset=2000 pa=11000 clean=true write=false va=300000"
        )
        with self.assertRaises(AssertionError):
            qualify_m46c.check_ui_refault(trace, 1, 182)


class BenchM46cVmTests(unittest.TestCase):
    def test_parses_timing_pair(self):
        self.assertEqual(
            bench_m46c_vm.parse_linux_log("boot\nM46C VM 12345 678\n", Path("linux.log")),
            (12345, 678),
        )

    def test_detects_early_kernel_panic(self):
        log = "[    1.889887] Kernel panic - not syncing: Attempted to kill init! exitcode=0x00000000\n"
        with self.assertRaises(RuntimeError) as error:
            bench_m46c_vm.parse_linux_log(log, Path("linux-0.log"))
        self.assertIn("Kernel panic", str(error.exception))

    def test_detects_probe_error_marker(self):
        with self.assertRaises(RuntimeError):
            bench_m46c_vm.parse_linux_log("M46C VM ERROR 3\n", Path("linux-1.log"))
