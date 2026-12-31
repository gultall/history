"""A failed M15d qualification attempt must invalidate earlier success evidence."""
import gzip
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
import qualify_m15d as q


class EvidenceTests(unittest.TestCase):
    def test_failed_build_or_boot_removes_success(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(q.gultall,'BUILD',Path(temp)):
            for build in [True,False]:
                directory=Path(temp)/'m15d/1-virtio'
                directory.mkdir(parents=True,exist_ok=True)
                for artifact in ['result.json','commands.json','final.ppm']:
                    (directory/artifact).write_text('stale')
                with patch.object(q.gultall,'build',side_effect=RuntimeError('build')), \
                     patch.object(q,'Guest',side_effect=RuntimeError('boot')), patch.dict(q.os.environ):
                    with self.assertRaises(RuntimeError):q.run(build=build)
                for artifact in ['result.json','commands.json','final.ppm']:
                    self.assertFalse((directory/artifact).exists())

    def test_rejects_historical_status_after_quit_and_input_error(self):
        evidence = Path(__file__).resolve().parents[1] / 'qualification/evidence/m15d-review'
        with tempfile.TemporaryDirectory() as temp:
            capture = Path(temp) / 'restored.ppm'
            for backend in ['1-virtio', '4-ps2']:
                for name in ['long-manual-restored', 'input-failure-2']:
                    with self.subTest(backend=backend, name=name):
                        capture.write_bytes(gzip.decompress(
                            (evidence / backend / (name+'.ppm.gz')).read_bytes()))
                        with self.assertRaisesRegex(AssertionError, 'Pager status remains'):
                            q.restored_pixels(capture)
