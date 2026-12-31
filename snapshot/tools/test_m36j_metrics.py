"""Regression checks for M36j comparison accounting."""
import unittest

from m36i_graphics import comparison_stats, timing_stats


TRACE = """M36i paint input 1 1000000
M36i paint input 2 2000000
M36i paint submit 2 3000000
M36i paint ack 2 5000000
M36i paint input 3 6000000
M36i paint submit 3 7000000
M36i paint ack 3 9000000
M36i paint timing boundary 10000000
M36i paint memory direct 16 0 4096 0 4096
M36i paint memory direct 32 0 8192 0 4096
"""
OUTPUT = """M36i output 1 4000000 complete 1 6000000 4000000 0
M36i output 1 6500000 empty 0
M36i output 1 7500000 interrupted 0 1 -11 8000000
M36i idle wake 9500000
M36i output 2 9900000 complete 1 10000001 8000000 0
M36i output 2 10000000 empty 0
M36i idle wake 10000000
M36i output 2 11000000 complete 1 12000000 8000000 0
M36i compositor memory 4000000 0 4096 4096 4096
M36i compositor memory 11000000 0 4096 4096 4096
"""


class ComparisonTests(unittest.TestCase):
    def test_replacement_cannot_match_a_prior_input(self):
        stats = comparison_stats(TRACE, OUTPUT, 'GOP writes', 'direct')
        self.assertEqual((stats['delivered'], stats['matched']), (3, 2))
        self.assertEqual(stats['unmatched'], [3])
        self.assertEqual(stats['distinct_completed_frames'], 1)
        self.assertEqual(stats['p95_ms'], 5)
        self.assertEqual(stats['max_sampled_client_spare_bytes'], 8192)
        self.assertEqual((stats['empty'], stats['interrupted']), (1, 1))
        self.assertEqual(stats['idle_wakes_during_stroke'], 1)
        self.assertEqual(stats['frame_gaps_ms'], [])

    def test_declared_transport_cannot_hide_fallback(self):
        with self.assertRaisesRegex(AssertionError, 'actually published'):
            comparison_stats(TRACE.replace('memory direct 32', 'memory copied 32'),
                             OUTPUT, 'GOP writes', 'direct')

    def test_interruption_has_no_completed_inputs(self):
        log = 'M36i output 1 7500000 interrupted 0 1 -11 8000000\n'
        stats = timing_stats(TRACE, log, 'GOP writes')
        self.assertEqual(stats['matched'], 0)
        self.assertEqual(stats['unmatched'], [1, 2, 3])
        self.assertIsNone(stats['p95_ms'])
        self.assertEqual(stats['interrupted'], 1)

    def test_drained_input_ends_the_workload(self):
        log = OUTPUT.replace('M36i idle wake 9500000',
                             'M36i output 2 8000000 complete 1 9100000 8500000 0\n'
                             'M36i output 2 9500000 empty 0\nM36i idle wake 9500000')
        stats = comparison_stats(TRACE, log, 'GOP writes', 'direct')
        self.assertEqual(stats['matched'], 3)
        self.assertEqual((stats['empty'], stats['interrupted']), (1, 1))
        self.assertEqual(stats['idle_wakes_during_stroke'], 0)
        self.assertEqual(stats['frame_gaps_ms'], [])


if __name__ == '__main__':
    unittest.main()
