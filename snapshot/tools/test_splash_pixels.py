from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from PIL import Image

from splash_pixels import ROOT, Splash


class SplashVersionTests(unittest.TestCase):
    def test_distinguishes_single_character_changes_in_guest_captures(self):
        evidence = ROOT / "qualification/evidence"
        cases = (
            ("m35-review/service.png", "Milestone 35", ("Milestone 34", "Milestone 36", "Milestone 35c")),
            ("m36c/version.png", "Milestone 36c", ("Milestone 36b", "Milestone 36")),
        )
        date = "2026.11.27"
        with TemporaryDirectory() as directory:
            ppm = Path(directory) / "capture.ppm"
            for filename, label, wrong_labels in cases:
                with Image.open(evidence / filename) as image:
                    image.convert("RGB").save(ppm)
                splash = Splash(ppm)
                with self.subTest(capture=filename):
                    splash.version(label, date)
                    splash.version_label(label)
                    with self.assertRaises(AssertionError):
                        splash.version(label, "2026.11.28")
                for wrong_label in wrong_labels:
                    with self.subTest(capture=filename, label=wrong_label):
                        with self.assertRaises(AssertionError):
                            splash.version(wrong_label, date)
                        with self.assertRaises(AssertionError):
                            splash.version_label(wrong_label)
