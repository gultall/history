"""Unit tests for M39d fault-trace and crash-digest causality verification."""
import unittest

import qualify_m39d as qualification


def _base_ext4_log(delay_block):
    return '\n'.join([
        'M39D CRASH_DIGEST_DELAY_START id=1',
        delay_block,
        'M39D DISK_PAGE_READ root=0x2000 va=0x400002000000',
        'M39D PAGE_IN root=0x2000 va=0x400002000000 fault=true',
        'M39D DISK_PAGE_READ root=0x3000 va=0x400002000000',
        'M39D PAGE_IN root=0x3000 va=0x400002000000 fault=true',
        'M39D DISK_PAGE_READ root=0x4000 va=0x400002000000',
        'M39D PAGE_IN root=0x4000 va=0x400002000000 fault=true',
        'M39D DISK_PAGE_READ root=0x5000 va=0x400002000000',
        'M39D PAGE_IN root=0x5000 va=0x400002000000 fault=true',
        'M39D PAGE_IN_OOM root=0x5000 va=0x410002000000',
        'M39D TABLE_ROLLBACK root=0x5000',
        'reason=demand-exhausted',
        'M39D MAPPINGS_RETIRED root=0x5000',
        'M39D DISK_PAGE_IO root=0x6000 va=0x420002000000',
        'reason=executable-io',
        'M39D MAPPINGS_RETIRED root=0x6000',
    ])


class VerifyFaultTraceTests(unittest.TestCase):
    def test_accepts_causal_distinct_root_completions(self):
        log = _base_ext4_log('\n'.join([
            'M39D MAPPINGS_RETIRED root=0x1000',
            'M39D REAPER_RETIRED_DURING_DIGEST root=0x1000',
            'M39D MAPPINGS_RETIRED root=0x2000',
            'M39D REAPER_RETIRED_DURING_DIGEST root=0x2000',
            'M39D CRASH_DIGEST_DELAY_END id=1 retired=2',
        ]))
        qualification.verify_fault_trace(log, ext4=True)

    def test_rejects_end_marker_before_second_witness(self):
        log = _base_ext4_log('\n'.join([
            'M39D MAPPINGS_RETIRED root=0x1000',
            'M39D REAPER_RETIRED_DURING_DIGEST root=0x1000',
            'M39D MAPPINGS_RETIRED root=0x2000',
            'M39D CRASH_DIGEST_DELAY_END id=1 retired=2',
            'M39D REAPER_RETIRED_DURING_DIGEST root=0x2000',
        ]))
        with self.assertRaises(AssertionError):
            qualification.verify_fault_trace(log, ext4=True)

    def test_rejects_duplicate_root_inside_window(self):
        log = _base_ext4_log('\n'.join([
            'M39D MAPPINGS_RETIRED root=0x1000',
            'M39D REAPER_RETIRED_DURING_DIGEST root=0x1000',
            'M39D REAPER_RETIRED_DURING_DIGEST root=0x1000',
            'M39D CRASH_DIGEST_DELAY_END id=1 retired=2',
        ]))
        with self.assertRaises(AssertionError):
            qualification.verify_fault_trace(log, ext4=True)

    def test_rejects_noncausal_second_root_retirement_before_first_completion(self):
        # Previous verifier only checked distinct roots inside the window and
        # accepted a second root whose mappings retired before the first completed.
        log = _base_ext4_log('\n'.join([
            'M39D MAPPINGS_RETIRED root=0x1000',
            'M39D MAPPINGS_RETIRED root=0x2000',
            'M39D REAPER_RETIRED_DURING_DIGEST root=0x1000',
            'M39D REAPER_RETIRED_DURING_DIGEST root=0x2000',
            'M39D CRASH_DIGEST_DELAY_END id=1 retired=2',
        ]))
        with self.assertRaises(AssertionError):
            qualification.verify_fault_trace(log, ext4=True)

    def test_rejects_insufficient_retired_count(self):
        log = _base_ext4_log('\n'.join([
            'M39D MAPPINGS_RETIRED root=0x1000',
            'M39D REAPER_RETIRED_DURING_DIGEST root=0x1000',
            'M39D MAPPINGS_RETIRED root=0x2000',
            'M39D REAPER_RETIRED_DURING_DIGEST root=0x2000',
            'M39D CRASH_DIGEST_DELAY_END id=1 retired=1',
        ]))
        with self.assertRaises(AssertionError):
            qualification.verify_fault_trace(log, ext4=True)
