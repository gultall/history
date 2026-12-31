import unittest

from qualify_m16_faults import funding_results


class FundingEvidence(unittest.TestCase):
    row = 'GRAPHICS funding budget=0 errno=-12 free-frames=100->100 live-slots=20->20\n'
    summary = 'GRAPHICS funding sweep PASS failure-sites=1\n'

    def test_complete_exact_rollback(self):
        self.assertEqual(funding_results('\x18\x1b[0m\x1b[?25h' + self.row + self.summary), [
            dict(budget=0, errno=-12, free_frame_delta=0, live_slot_delta=0),
        ])

    def test_rejects_incomplete_or_inexact_evidence(self):
        for evidence in [
            self.summary,
            self.row,
            self.row + self.row + self.summary,
            self.row.replace('budget=0', 'budget=1') + self.summary,
            self.row.replace('errno=-12', 'errno=-16') + self.summary,
            self.row.replace('100->100', '100->99') + self.summary,
            self.row.replace('20->20', '20->21') + self.summary,
            self.row + self.summary.replace('sites=1', 'sites=2'),
        ]:
            with self.subTest(evidence=evidence), self.assertRaises(AssertionError):
                funding_results(evidence)
