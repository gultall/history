"""Compare guest pixels with the generated masks; never produce guest output."""
import functools
from pathlib import Path
import tempfile
from generate_terminal_font import generate

PALETTE = [(0,0,0),(170,0,0),(0,170,0),(170,85,0),
           (0,0,170),(170,0,170),(0,170,170),(170,170,170),
           (85,85,85),(255,85,85),(85,255,85),(255,255,85),
           (85,85,255),(255,85,255),(85,255,255),(255,255,255)]


@functools.lru_cache(maxsize=1)
def masks():
    with tempfile.TemporaryDirectory(prefix='gultall-font-') as directory:
        root = Path(directory)
        generate(root)
        return tuple((root / f'terminal-{weight}.bin').read_bytes()
                     for weight in ['regular', 'bold'])


def glyph(code, bold=False, foreground=7, background=0):
    mask = masks()[int(bold)][(code-32)*192:(code-31)*192]
    fg, bg = PALETTE[foreground], PALETTE[background]
    return bytes((fg[c]*a+bg[c]*(255-a)+127)//255 for a in mask for c in range(3))


def cell(width, pixels, column, row):
    return b''.join(pixels[((row*16+y)*width+column*12)*3:
                           ((row*16+y)*width+column*12+12)*3] for y in range(16))
