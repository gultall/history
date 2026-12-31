#!/usr/bin/env python3
"""Unit tests for M39e trace and physical-frame reclamation verification."""
import unittest

import qualify_m39e


def sample_log():
    return '\n'.join([
        'M39E MAP root=0x1000 base=0x5000 length=0x4000 instance=60 inode=35 offset=0x0',
        'M39E FILL root=0x1000 va=0x8000 offset=0x3000 fault=true space=16',
        'M39E INSTALLED root=0x1000 va=0x8000 space=16',
        'M39E UNMAP root=0x1000 base=0x5000 length=0x4000 space=16',
        'M39E FIRST_COPY_LOCKED root=0x2000',
        'M39E COPY_DONE root=0x2000 op=5',
        'M39E MAP root=0x2000 base=0x6000 length=0x1000 instance=60 inode=36 offset=0x0',
        'M39E FILL root=0x2000 va=0x7000 offset=0x1000 fault=false space=32',
        'M39E PAUSE root=0x3000 va=0x9000',
        'M39E DATA_FILL_RELEASE root=0x3000 va=0x9000',
        'M39E WITNESS root=0x3000 value=0x61',
        'M39E COPY_DONE root=0x3000 op=6',
        'M39E UNMAP root=0x3000 base=0x9000 length=0x1000 space=48',
        # Stale fill discard (3 total stale fills; first is watched)
        'M39E FRAME_ALLOC root=0x4000 va=0xa000 pa=0x100000 kind=data lifetime=1 space=64',
        'M39E STALE root=0x4000 va=0xa000 space=64',
        'M39E FRAME_RECLAIMED root=0x4000 va=0xa000 pa=0x100000 kind=data lifetime=1 space=64',
        'M39E STALE root=0x4000 va=0xa000 space=64',
        'M39E STALE root=0x4100 va=0xa000 space=65',
        # EOF failed page-in
        'M39E FILL root=0x5000 va=0xb000 offset=0x8000 fault=true space=80',
        'M39E FRAME_ALLOC root=0x5000 va=0xb000 pa=0x101000 kind=data lifetime=2 space=80',
        'M39E FRAME_RECLAIMED root=0x5000 va=0xb000 pa=0x101000 kind=data lifetime=2 space=80',
        'reason=file-mapping-eof',
        'reason=file-mapping-io',
        'reason=demand-exhausted',
        # TABLE_OOM failed installation rollback (table + data)
        'M39E FRAME_ALLOC root=0x6000 va=0x40000000 pa=0x102000 kind=data lifetime=3 space=96',
        'M39E FRAME_ALLOC root=0x6000 va=0x40000000 pa=0x103000 kind=table lifetime=4 space=96',
        'M39E TABLE_OOM root=0x6000 va=0x40000000 space=96',
        'M39E FRAME_RECLAIMED root=0x6000 va=0x40000000 pa=0x103000 kind=table lifetime=4 space=96',
        'M39E FRAME_RECLAIMED root=0x6000 va=0x40000000 pa=0x102000 kind=data lifetime=3 space=96',
        # Explicit munmap (data + table)
        'M39E FRAME_ALLOC root=0x7000 va=0x200000 pa=0x104000 kind=data lifetime=5 space=112',
        'M39E FRAME_ALLOC root=0x7000 va=0x200000 pa=0x105000 kind=table lifetime=6 space=112',
        'M39E INSTALLED root=0x7000 va=0x200000 space=112',
        'M39E FRAME_RECLAIMED root=0x7000 va=0x200000 pa=0x104000 kind=data lifetime=5 space=112',
        'M39E FRAME_RECLAIMED root=0x7000 va=0x200000 pa=0x105000 kind=table lifetime=6 space=112',
        'M39E UNMAP root=0x7000 base=0x200000 length=0x1000 space=112',
        # Victim/process exit teardown without munmap (data + table)
        'M39E FRAME_ALLOC root=0x8000 va=0x200000 pa=0x106000 kind=data lifetime=7 space=128',
        'M39E FRAME_ALLOC root=0x8000 va=0x200000 pa=0x107000 kind=table lifetime=8 space=128',
        'M39E INSTALLED root=0x8000 va=0x200000 space=128',
        'M39E FRAME_RECLAIMED root=0x8000 va=0x200000 pa=0x106000 kind=data lifetime=7 space=128',
        'M39E FRAME_RECLAIMED root=0x8000 va=0x200000 pa=0x107000 kind=table lifetime=8 space=128',
    ])


class TestQualifyM39e(unittest.TestCase):
    def test_valid_trace_passes(self):
        qualify_m39e.assert_trace(sample_log())

    def test_rejects_reported_trace_loss(self):
        with self.assertRaisesRegex(AssertionError, "trace is incomplete"):
            qualify_m39e.assert_trace(sample_log() + "\nM39E TRACE_LOST reason=allocation")

    def test_rejects_reclaim_from_reused_address_space_root(self):
        log = sample_log().replace(
            'M39E FRAME_RECLAIMED root=0x7000 va=0x200000 pa=0x104000 kind=data lifetime=5 space=112',
            'M39E FRAME_RECLAIMED root=0x7000 va=0x200000 pa=0x104000 kind=data lifetime=5 space=113',
        )
        with self.assertRaisesRegex(AssertionError, "Reclaimed untracked frame"):
            qualify_m39e.assert_trace(log)

    def test_rejects_leaked_data_frame(self):
        log = sample_log().replace(
            'M39E FRAME_RECLAIMED root=0x7000 va=0x200000 pa=0x104000 kind=data lifetime=5 space=112\n',
            '',
        )
        with self.assertRaises(AssertionError):
            qualify_m39e.assert_trace(log)

    def test_rejects_leaked_table_frame_on_table_oom(self):
        log = sample_log().replace(
            'M39E FRAME_RECLAIMED root=0x6000 va=0x40000000 pa=0x103000 kind=table lifetime=4 space=96\n',
            '',
        )
        with self.assertRaises(AssertionError):
            qualify_m39e.assert_trace(log)

    def test_rejects_missing_teardown_reclamation(self):
        log = '\n'.join(
            line for line in sample_log().splitlines()
            if 'root=0x8000' not in line
        )
        with self.assertRaises(AssertionError):
            qualify_m39e.assert_trace(log)

    def test_rejects_missing_eof_reclamation(self):
        log = '\n'.join(
            line for line in sample_log().splitlines()
            if not (line.startswith('M39E FRAME_') and 'root=0x5000' in line)
        )
        with self.assertRaises(AssertionError):
            qualify_m39e.assert_trace(log)


if __name__ == '__main__':
    unittest.main()
