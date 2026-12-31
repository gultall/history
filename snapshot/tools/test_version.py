"""Version handoff input validation; kernel consumes only the derived result."""
import json
import unittest
import gultall


class VersionTests(unittest.TestCase):
    def test_valid_identifiers_and_display_bounds(self):
        for label in ['Milestone 12c', 'Milestone 13', 'A' * 40, 'quote " and slash \\']:
            self.assertEqual(gultall.version_label(json.dumps(dict(version=1, label=label))), label)

    def test_unknown_on_missing_malformed_or_ambiguous_input(self):
        for data in [b'', b'\xff', 'null', '[]', '1', '{}',
                     '{"version":1,"label":"a","label":"b"}',
                     '{"version":1,"label":"a",}', '//comment\n{}']:
            self.assertIsNone(gultall.version_label(data))
        for fields in [dict(version=True, label='a'), dict(version=2, label='a'),
                       dict(version=1, label='a', extra=1), dict(version=1, label=1),
                       *[dict(version=1, label=s) for s in ['', 'a'*41, 'bad\nlabel', 'é', '\0']]]:
            self.assertIsNone(gultall.version_label(json.dumps(fields)))
