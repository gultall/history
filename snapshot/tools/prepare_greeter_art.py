#!/usr/bin/env python3
"""Regenerate the greeter's RGB scene and RGBA icon crops using Pillow."""

from pathlib import Path

from PIL import Image


ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / 'gui_mockups/login screen.png'
OUTPUT = ROOT / 'payloads/greeter/art'


def forest(reference):
    scene = reference.copy()
    pixels = scene.load()
    left, right, top, bottom = 338, 1335, 103, 832
    # Replace the mock dialog with the colors on each side. The native
    # renderer supplies the real dialog and its shadow over this area.
    for y in range(top, bottom):
        start, end = pixels[left, y], pixels[right, y]
        for x in range(left + 1, right):
            mix = (x - left) / (right - left)
            color = tuple(round(a + (b - a) * mix) for a, b in zip(start, end))
            strength = min(1, (x - left) / 18, (right - x) / 18, (y - top) / 22, (bottom - y) / 20)
            pixels[x, y] = tuple(round(a * (1 - strength) + b * strength)
                                 for a, b in zip(pixels[x, y], color))
    return scene.resize((640, 360), Image.Resampling.LANCZOS)


def sprite(reference, bounds, coverage):
    icon = reference.crop(bounds).convert('RGBA')
    pixels = icon.load()
    for y in range(icon.height):
        for x in range(icon.width):
            r, g, b, _ = pixels[x, y]
            edge = min(1, x / 5, y / 5, (icon.width - 1 - x) / 5, (icon.height - 1 - y) / 5)
            alpha = min(255, max(0, coverage(r, g, b)))
            pixels[x, y] = r, g, b, round(alpha * edge)
    return icon


def main():
    reference = Image.open(SOURCE).convert('RGB')
    OUTPUT.mkdir(exist_ok=True, parents=True)
    (OUTPUT / 'forest.rgb').write_bytes(forest(reference).tobytes())
    icons = (
        ('monitor', (398, 148, 445, 198), lambda r, g, b: (max(r, g, b) - 160) * 14),
        ('greeting', (468, 229, 623, 372), lambda r, g, b: 255),
        ('power', (431, 694, 473, 738), lambda r, g, b: (r - max(g, b) - 8) * 10),
        ('restart', (672, 696, 714, 737), lambda r, g, b: (b - r - 24) * 9),
        ('warning', (659, 586, 702, 625), lambda r, g, b: (r - b - 12) * 8),
    )
    for name, bounds, coverage in icons:
        (OUTPUT / f'{name}.rgba').write_bytes(sprite(reference, bounds, coverage).tobytes())


if __name__ == '__main__':
    main()
