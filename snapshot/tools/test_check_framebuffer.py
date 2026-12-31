"""Regression checks for capture evidence, including deliberately damaged pixels."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import check_framebuffer as fb


class CaptureTests(unittest.TestCase):
    def test_missing_and_extra_pixels_fail(self):
        # Independent 5x7 A fixture, doubled with cell and line spacing.
        glyph = ['01110', '10001', '10001', '11111', '10001', '10001', '10001']
        pixels = bytearray(24 * 16 * 3)
        for y, row in enumerate(glyph):
            for x, bit in enumerate(row):
                if bit == '1':
                    for dy in range(2):
                        for dx in range(2):
                            offset = ((y * 2 + dy) * 24 + x * 2 + dx) * 3
                            pixels[offset:offset + 3] = b'\xff' * 3
        with tempfile.TemporaryDirectory() as directory:
            image = Path(directory) / 'capture.ppm'
            serial = Path(directory) / 'serial.log'
            serial.write_text('fixture')
            with patch.object(fb, 'expected_rows', return_value=['A']):
                def verify(data):
                    image.write_bytes(b'P6\n24 16\n255\n' + data)
                    return fb.check(image, serial)
                self.assertTrue(verify(pixels)['passed'])
                damaged = pixels.copy()
                damaged[6:9] = b'\0' * 3  # Remove a white pixel.
                self.assertEqual(verify(damaged)['mismatched_pixels'], 1)
                damaged = pixels.copy()
                damaged[-3:] = b'\xff' * 3  # Corrupt black padding.
                self.assertEqual(verify(damaged)['first_mismatch'], [23, 15])
            image.write_bytes(b'P6\n24 16\n255\n' + pixels[:-1])
            with self.assertRaises(ValueError):
                fb.read_ppm(image)

    def test_serial_scope_and_missing_markers(self):
        transcript = ('SPLASH complete: textual console active\n'
                      'CPUS discovered=4 online=4\n\nVM: PASS\nABC')
        self.assertEqual(len(fb.expected_rows(transcript, 1280)), 2)
        self.assertEqual(len(fb.expected_rows(transcript, 1280, True)), 4)
        intervening = transcript.replace('\nVM:', '\nBCBC\nCOMMIT: PASS\n\nVM:')
        rows = fb.expected_rows(intervening, 1280, True)
        self.assertEqual(rows[-5:], ['', 'BCBC', 'COMMIT: PASS', '', 'VM: PASS'])
        with self.assertRaises(ValueError):
            fb.expected_rows(transcript.replace('VM:', 'missing:'), 1280, True)
        with self.assertRaises(ValueError):
            fb.expected_rows(transcript.replace('online=4', 'online=3'), 1280)
        with self.assertRaises(ValueError):
            fb.expected_rows('no transition', 1280)


if __name__ == '__main__':
    unittest.main()
