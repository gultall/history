#!/usr/bin/env python3
"""Generate the Gultall panorama panel and boot text masks."""
from pathlib import Path
import sys

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
MOCKUP = ROOT / "gui_mockups/Gultall Boot Splash.png"
HINT = (1015, 721, 1365, 773)
BUILD_FIELD = (311, 722, 604, 773)


def clear_text(image, rect):
    # Interpolate clean endpoints to preserve the panel gradient.
    left, top, right, bottom = rect
    for y in range(top, bottom):
        a, b = image.getpixel((left, y)), image.getpixel((right, y))
        for x in range(left + 1, right):
            rgb = tuple(l + (r - l) * (x - left) // (right - left)
                        for l, r in zip(a, b, strict=True))
            image.putpixel((x, y), rgb)


def glyph_mask(font, glyph):
    # The kernel reads a 32 by 40 cell with baseline 32, up to its advance.
    cell = Image.new("L", (32, 40))
    ImageDraw.Draw(cell).text((0, 32), glyph, font=font, fill=255, anchor="ls")
    return round(font.getlength(glyph)), cell


def artwork():
    panel = Image.new("RGB", (1672, 941), "#788b98")
    draw = ImageDraw.Draw(panel)
    draw.rectangle((277, 142, 1401, 805), "#171717")
    draw.rectangle((273, 138, 1397, 801), "#ffffff", "#171717", 2)
    draw.rectangle((279, 144, 1395, 799), "#888888")
    draw.rectangle((279, 144, 1391, 795), "#dddddd")
    draw.rectangle((294, 157, 1377, 476), "#111111")
    with Image.open(ROOT / "gui_mockups/Gultall Panorama.png") as banner:
        assert banner.size == (1080, 316)
        panel.paste(banner, (296, 159))
    draw.rectangle((323, 695, 1349, 698), "#ffffff")
    draw.rectangle((323, 695, 1349, 696), "#888888")
    draw.rectangle((377, 577, 1294, 613), "#ffffff", "#161616", 2)
    draw.line((379, 610, 379, 579, 1291, 579), "#888888", 3)
    return panel


def generate(destination):
    image = artwork()
    font_path = ROOT / "vendor/liberation-sans/LiberationSans-Regular.ttf"
    hint = image.crop(HINT)
    draw = ImageDraw.Draw(hint)
    draw.rounded_rectangle((103, 3, 169, 41), 5, "#eeeeee", "#222222", 2)
    font = ImageFont.truetype(str(font_path), 24, layout_engine=ImageFont.Layout.BASIC)
    draw.text((136, 32), "Esc", font=font, fill="#111111", anchor="ms")
    cursor = 180
    for char in "Text mode":
        draw.text((cursor, 32), char, font=font, fill="#111111", anchor="ls")
        cursor += round(font.getlength(char))
    (destination / "splash-hint.rgb").write_bytes(hint.tobytes())
    (destination / "splash.rgb").write_bytes(image.tobytes())

    for size in (24, 30, 32):
        font = ImageFont.truetype(str(font_path), size, layout_engine=ImageFont.Layout.BASIC)
        masks = bytearray()
        for code in range(32, 127):
            advance, cell = glyph_mask(font, chr(code))
            masks.extend((advance,))
            masks.extend(cell.tobytes())
        (destination / f"splash-font-{size}.bin").write_bytes(masks)


if __name__ == "__main__":
    generate(Path(sys.argv[1]))
