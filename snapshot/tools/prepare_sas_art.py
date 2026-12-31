#!/usr/bin/env python3
"""Generate the Gultall Security artwork from gui_mockups/sas.svg."""

from copy import deepcopy
from io import BytesIO
from pathlib import Path
import subprocess
import xml.etree.ElementTree as ET

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
SVG = '{http://www.w3.org/2000/svg}'
OUTPUT = ROOT / 'payloads/compositor/art'


def render(definitions, shapes, viewbox, mode):
    _, _, width, height = viewbox
    document = ET.Element(f'{SVG}svg', width=str(width), height=str(height),
                          viewBox=' '.join(map(str, viewbox)))
    document.append(definitions)
    document.extend(shapes)
    encoded = subprocess.run(['rsvg-convert'], input=ET.tostring(document),
                             check=True, capture_output=True).stdout
    with Image.open(BytesIO(encoded)) as image:
        return image.convert(mode).tobytes()


def main():
    source = ET.parse(ROOT / 'gui_mockups/sas.svg').getroot()
    definitions, *elements = source
    # The mockup places all wallpaper shapes before the dialog drop shadow.
    split = next(i for i, shape in enumerate(elements)
                 if shape.tag == f'{SVG}rect' and shape.get('x') == '114'
                 and shape.get('y') == '38')
    wallpaper = [deepcopy(shape) for shape in elements[:split]]
    wallpaper[0].attrib.pop('rx')  # The wallpaper must cover every screen pixel.
    panel = [deepcopy(shape) for shape in elements[split:] if shape.tag != f'{SVG}text']
    lock = next(shape for shape in panel if shape.get('stroke') == '#5ac5ff')
    lock.set('stroke', '#6c8296')
    lock.set('stroke-width', '1')  # The compositor paints the current focus.
    OUTPUT.mkdir(exist_ok=True)
    (OUTPUT / 'sas-wallpaper.rgb').write_bytes(
        render(definitions, wallpaper, (0, 0, 600, 350), 'RGB'))
    (OUTPUT / 'sas-panel.rgba').write_bytes(
        render(definitions, panel, (108, 31, 387, 298), 'RGBA'))


if __name__ == '__main__':
    main()
