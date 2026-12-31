"""Serial qualification checks for expected and unexpected boot panics."""
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import Mock, patch

from qualify_m12c import wait


class SerialWaitTest(TestCase):
    def test_waits_for_expected_panic_detail_in_later_read(self):
        guest = SimpleNamespace(
            text=Mock(side_effect=['FATAL kernel panic\n',
                                   'FATAL kernel panic\ninvalid system-disk setting\n']),
            proc=SimpleNamespace(poll=lambda: None),
        )
        with patch('qualify_m12c.time.sleep'):
            wait(guest, 'invalid system-disk setting', expected_fatal=True)
        self.assertEqual(guest.text.call_count, 2)

    def test_expected_panic_still_requires_the_exact_detail(self):
        guest = SimpleNamespace(
            text=lambda: 'FATAL kernel panic\nunrelated error\n',
            proc=SimpleNamespace(poll=lambda: 1),
        )
        with self.assertRaisesRegex(ValueError, 'missing invalid system-disk setting'):
            wait(guest, 'invalid system-disk setting', expected_fatal=True)

    def test_unexpected_panic_still_aborts(self):
        guest = SimpleNamespace(
            text=lambda: 'FATAL kernel panic\n',
            proc=SimpleNamespace(poll=lambda: None),
        )
        with patch('qualify_m12c.time.sleep') as sleep:
            with self.assertRaisesRegex(ValueError, 'missing desktop ready'):
                wait(guest, 'desktop ready')
        sleep.assert_not_called()
