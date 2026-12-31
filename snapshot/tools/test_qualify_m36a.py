"""Check which disk observations authorize logout in M36a qualification."""
import unittest
from unittest.mock import patch

import qualify_m36a as qualification


class RoleDenialTests(unittest.TestCase):
    def test_waits_for_complete_marker(self):
        with (patch.object(qualification, 'data_snapshot'),
              patch.object(qualification, 'read_file',
                           side_effect=[None, b'', b'ref', b'refused']) as read,
              patch.object(qualification, 'time') as clock):
            clock.monotonic.return_value = 0
            qualification.wait_for_role_denial(None, None, None)
        self.assertEqual(read.call_count, 4)

    def test_missing_empty_and_incorrect_markers_time_out(self):
        for observed in (None, b'', b'ref', b'refused\n'):
            with (self.subTest(observed=observed),
                  patch.object(qualification, 'data_snapshot'),
                  patch.object(qualification, 'read_file', return_value=observed),
                  patch.object(qualification, 'time') as clock):
                clock.monotonic.side_effect = [0, 15]
                with self.assertRaisesRegex(AssertionError, 'marker write did not complete'):
                    qualification.wait_for_role_denial(None, None, None)
