#!/usr/bin/env python3
"""Reproducible ASCII cell masks; invoked by gultall-core's build script, offline."""
import hashlib
from pathlib import Path
import sys
import PIL
from PIL import Image, ImageDraw, ImageFont, features

ROOT = Path(__file__).resolve().parent.parent
SOURCES = {
    'Regular': 'fb3b2575d7b0657359707993288f12a7360344d39387bb26050e276d61f6bd2a',
    'Bold': '0198e841824025f8876e5c297f0b9b497ee8d6eb9969710a3328e1303f996ec3',
}


def generate(destination):
    if PIL.__version__ != '12.3.0' or features.version('freetype2') != '2.14.3':
        raise RuntimeError('terminal font generation requires Pillow 12.3.0 / FreeType 2.14.3')
    for weight, expected in SOURCES.items():
        path = ROOT / 'vendor/jetbrains-mono' / f'JetBrainsMonoNL-{weight}.ttf'
        if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            raise RuntimeError(f'font source hash mismatch: {path}')
        font = ImageFont.truetype(str(path), 14, layout_engine=ImageFont.Layout.BASIC)
        masks = bytearray()
        for code in range(32, 127):
            # Common baseline 13, centered advance 8 in the existing 12x16 cell.
            box = font.getbbox(chr(code), anchor='ls')
            if not (0 <= box[0]+2 <= box[2]+2 <= 12 and 0 <= box[1]+13 <= box[3]+13 <= 16):
                raise RuntimeError(f'clipped {weight} U+{code:04X}: {box}')
            image = Image.new('L', (12, 16))
            ImageDraw.Draw(image).text((2, 13), chr(code), font=font, fill=255, anchor='ls')
            if code != 32 and not image.getbbox():
                raise RuntimeError(f'missing glyph U+{code:04X}')
            masks.extend(image.tobytes())
        (destination / f'terminal-{weight.lower()}.bin').write_bytes(masks)


if __name__ == '__main__':
    generate(Path(sys.argv[1]))
