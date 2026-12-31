"""Historical incomplete evidence must not qualify the new authority matrix."""
import gzip
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import qualify_m15e as q


class EvidenceTests(unittest.TestCase):
    def test_previous_demonstration_is_insufficient(self):
        archive=Path(__file__).resolve().parents[1]/'qualification/evidence/m15e/1-virtio/serial.log.gz'
        text=gzip.decompress(archive.read_bytes()).decode(errors='replace')
        # This was the previous authority assertion and accepted this transcript.
        self.assertIn('INPUT authority PASS',text)
        with self.assertRaises(AssertionError):q.authority_evidence(text)

    def test_missing_boundaries_and_stale_led_completion(self):
        archive=Path(__file__).resolve().parents[1]/'qualification/evidence/m15e-corrections/validator-input.log.gz'
        text=gzip.decompress(archive.read_bytes()).decode()
        q.authority_evidence(text,ps2=True)
        with self.assertRaises(AssertionError):
            q.authority_evidence(text, ps2=True, create=True)
        for marker in ['AUTH parked read PASS', 'AUTH pending LED drain PASS',
                       'AUTH real key ready', 'AUTH checkpoint stage=13 task=']:
            with self.subTest(marker=marker):
                defective=text.replace(marker,'missing',1)
                self.assertIn('INPUT authority PASS',defective) # previous check accepted it
                with self.assertRaises(AssertionError):q.authority_evidence(defective,ps2=True)
        stale=text.rsplit('I8042 LED ACK mask=0',1)
        defective='I8042 LED ACK mask=3'.join(stale)
        with self.assertRaises(AssertionError):q.authority_evidence(defective,ps2=True)

    def test_failed_build_or_boot_invalidates_previous_result(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(q.gultall,'BUILD',Path(temp)):
            directory=Path(temp)/'m15e/1-virtio'
            directory.mkdir(parents=True)
            for build in [True,False]:
                for artifact in ['result.json','commands.json']:
                    (directory/artifact).write_text('stale success')
                with patch.object(q.gultall,'build',side_effect=RuntimeError('build')), \
                     patch.object(q,'Guest',side_effect=RuntimeError('boot')), patch.dict(q.os.environ):
                    with self.assertRaises(RuntimeError):q.run(build=build)
                self.assertFalse((directory/'result.json').exists())
                self.assertFalse((directory/'commands.json').exists())
