"""Failed rich-manual reruns must invalidate previous success artifacts."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
import qualify_m15c as q

class EvidenceTests(unittest.TestCase):
    def test_failed_build_and_boot_invalidate_success(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(q.gultall,'BUILD',Path(temp)):
            for build in [True,False]:
                directory=Path(temp)/'m15c/1-virtio';directory.mkdir(parents=True,exist_ok=True)
                for artifact in ['result.json','commands.json','final.ppm']:(directory/artifact).write_text('stale')
                with patch.object(q.gultall,'build',side_effect=RuntimeError('build')), patch.object(q,'Guest',side_effect=RuntimeError('boot')), patch.dict(q.os.environ):
                    with self.assertRaises(RuntimeError):q.run(1,build=build)
                for artifact in ['result.json','commands.json','final.ppm']:self.assertFalse((directory/artifact).exists())
