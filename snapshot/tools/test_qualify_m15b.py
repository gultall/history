"""Qualification infrastructure must not report a previous run's success."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
import qualify_m15b as q


class EvidenceTests(unittest.TestCase):
    def test_failed_rerun_invalidates_success_before_build_or_boot(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(q.gultall, 'BUILD', Path(temp)):
            for name,runner in [('console-4',lambda build:q.run(4,build)),
                                ('allocations-4',lambda build:q.focused(4,True,build)),
                                ('normal-4',lambda build:q.focused(4,False,build))]:
                for build in [True,False]:
                    with self.subTest(name=name,build=build):
                        directory=Path(temp)/'m15b'/name
                        directory.mkdir(parents=True,exist_ok=True)
                        for artifact in ['result.json','commands.json','final.ppm']:
                            (directory/artifact).write_text('stale success')
                        with patch.object(q.gultall,'build',side_effect=RuntimeError('build failed')), \
                             patch.object(q,'Guest',side_effect=RuntimeError('boot failed')), \
                             patch.dict(q.os.environ):
                            with self.assertRaises(RuntimeError):runner(build)
                        for artifact in ['result.json','commands.json','final.ppm']:
                            self.assertFalse((directory/artifact).exists())


if __name__ == '__main__':
    unittest.main()
