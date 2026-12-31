"""The qualification validator must reject incomplete or contradictory runs."""
import unittest
import qualify_m11c as q


class ValidatorTests(unittest.TestCase):
    def test_required_markers(self):
        text='\n'.join(q.REQUIRED + q.RECOVERY_MARKERS)
        q.validate_focused(text, 33)
        for marker in q.REQUIRED:
            with self.subTest(marker=marker), self.assertRaises(ValueError):
                q.validate_focused(text.replace(marker, ''), 33)
        for marker in q.RECOVERY_MARKERS:
            with self.subTest(missing_recovery=marker), self.assertRaises(ValueError):
                q.validate_focused(text.replace(marker, '', 1), 33)
            with self.subTest(extra_recovery=marker), self.assertRaises(ValueError):
                q.validate_focused(text+'\n'+marker, 33)
        for extra in ['FATAL', 'USER_FAULT', q.REQUIRED[0]]:
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                q.validate_focused(text+'\n'+extra, 33)
        with self.assertRaises(ValueError):
            q.validate_focused(text, 0)
