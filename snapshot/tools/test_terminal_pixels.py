"""Font generation determinism and strict mixed-font framebuffer validation."""
import hashlib
from pathlib import Path
import tempfile
import unittest
from generate_terminal_font import generate
from terminal_pixels import glyph
from qualify_m11c import framebuffer_lines
from qualify_m12c import has_console_text


class TerminalPixels(unittest.TestCase):
    def test_generation_repeats_and_weights_differ(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)
            generate(root)
            first=[(root/f'terminal-{w}.bin').read_bytes() for w in ['regular','bold']]
            generate(root)
            second=[(root/f'terminal-{w}.bin').read_bytes() for w in ['regular','bold']]
            self.assertEqual(first,second)
            self.assertNotEqual(first[0],first[1])
            self.assertTrue(all(len(data)==95*192 for data in first))
            # Pin outputs as well as inputs to detect changed rasterization.
            self.assertEqual([hashlib.sha256(data).hexdigest() for data in first],
                             OUTPUT_HASHES)

    def test_default_weights_cursor_and_damage(self):
        with tempfile.TemporaryDirectory() as directory:
            path=Path(directory)/'cells.ppm'
            for bold in [False,True]:
                for cursor in [False,True]:
                    data=glyph(ord('g'),bold)
                    if cursor:
                        data=data[:-36]+bytes(b ^ 255 for b in data[-36:])
                    path.write_bytes(b'P6\n12 16\n255\n'+data)
                    self.assertEqual(framebuffer_lines(path),['g'])
                    self.assertTrue(has_console_text(path,'g'))
                    self.assertFalse(has_console_text(path,'R'))
                    broken=bytearray(data);broken[1]=123
                    path.write_bytes(b'P6\n12 16\n255\n'+broken)
                    self.assertFalse(has_console_text(path,'g'))
                    with self.assertRaisesRegex(ValueError,'damaged/unknown glyph'):
                        framebuffer_lines(path)


OUTPUT_HASHES = ['c64f3d32fbcd5b9de246e09ef55fcfd65e6c6fab4bbbe46792de059c6a968917', '2e8811d5da237df68a7de97a87149520f5ad622c1a2a13bf60a36431e2226da6']
