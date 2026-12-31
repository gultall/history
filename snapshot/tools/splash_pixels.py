"""Compare a Gultall splash capture with the source artwork and text masks."""
from bisect import bisect_left
from functools import lru_cache
import re

from PIL import Image, ImageDraw, ImageFont

from check_framebuffer import read_ppm
from generate_splash import BUILD_FIELD, HINT, MOCKUP, ROOT, artwork, clear_text, glyph_mask

WIDTH, HEIGHT = 1672, 941
BUILD_LEFT, BUILD_TOP, BUILD_WIDTH = 325, 721, 700


def axis(target, fitted, source, edge):
    margin = (target - fitted) // 2 + fitted * edge // source
    far = target - margin
    return (
        [x * edge // margin for x in range(margin)]
        + [edge + x * (source - 2 * edge) // (far - margin) for x in range(far - margin)]
        + [source - edge + x * edge // margin for x in range(margin)]
    )


class Splash:
    def __init__(self, capture):
        self.width, self.height, self.rgb = read_ppm(capture)
        self.panorama = self.rgb[:3] == bytes.fromhex("788b98")
        w, h = self.width, self.height
        self.x = axis(w, min(w, h * WIDTH // HEIGHT), WIDTH, 230)
        self.y = axis(h, min(h, w * HEIGHT // WIDTH), HEIGHT, 118)

    def pixel(self, x, y):
        offset = (y * self.width + x) * 3
        return tuple(self.rgb[offset:offset + 3])

    def at(self, sx, sy):
        return self.pixel(bisect_left(self.x, sx), bisect_left(self.y, sy))

    def artwork(self):
        if self.panorama:
            art = artwork()
        else:
            with Image.open(MOCKUP) as source:
                art = source.convert("RGB")
        # Sample wallpaper, panel, wordmark and lower screen corners. No
        # generated texture is read by this check.
        for x, y in [(0, 0), (0, self.height - 1), (self.width - 1, self.height - 1),
                     (self.width // 2, self.height // 3)]:
            assert self.pixel(x, y) == art.getpixel((self.x[x], self.y[y]))
        left, top, right, bottom = 540, 356, 1137, 445
        if self.panorama:
            left, top, right, bottom = 326, 178, 801, 302
        samples = [(x, y) for y, sy in enumerate(self.y) if top <= sy < bottom
                   for x, sx in enumerate(self.x) if left <= sx < right and (x + y) % 13 == 0]
        assert samples and all(self.pixel(x, y) == art.getpixel((self.x[x], self.y[y]))
                               for x, y in samples), "Gultall wordmark changed"

    def label(self, value, x, top, size, *, centered=True):
        font = label_font(size)
        width = sum(round(font.getlength(c)) for c in value)
        mask = Image.new("L", (width, 40))
        draw = ImageDraw.Draw(mask)
        cursor = 0
        for c in value:
            draw.text((cursor, 32), c, font=font, fill=255, anchor="ls")
            cursor += round(font.getlength(c))
        if centered:
            x -= width // 2
        expected = [(i, j) for j, sy in enumerate(self.y) if top <= sy < top + 40
                    for i, sx in enumerate(self.x) if x <= sx < x + width
                    and mask.getpixel((sx - x, sy - top)) >= 205]
        def ink(i, j):
            return max(self.pixel(i, j)) < 95 if self.panorama else min(self.pixel(i, j)) >= 160
        assert expected and sum(ink(i, j) for i, j in expected) >= .92 * len(expected), (
            f"Missing splash text {value!r}")

    def version(self, label, date):
        if not isinstance(date, str) or not re.fullmatch(r"[0-9]{4}\.[0-9]{2}\.[0-9]{2}", date):
            raise ValueError("Supply the tested build's date as YYYY.MM.DD")
        self._version_pixels(label, date)

    def version_label(self, label):
        """Check the label and date delimiter for witnesses that assert the label alone."""
        self._version_pixels(label, None)

    def _version_pixels(self, label, date):
        if label.startswith("Milestone "):
            label = "Build M" + label.removeprefix("Milestone ")
        prefix = f"{label} ("
        # The digits all have the same advance in this font, so the complete
        # width is known even for label-only checks of compressed long labels.
        value = f"{prefix}{date or '0000.00.00'})"
        cells = [glyph_mask(label_font(24), c) for c in value]
        width = sum(advance for advance, _ in cells)
        visible = min(width, BUILD_WIDTH)
        mask = Image.new("L", (width, 40))
        cursor = 0
        for advance, cell in cells:
            mask.paste(cell.crop((0, 0, advance, 40)), (cursor, 0))
            cursor += advance
        background = version_background(self.panorama)
        ink = 17 if self.panorama else 245
        right = HINT[0]
        if date is None:
            prefix_width = sum(advance for advance, _ in cells[:len(prefix)])
            right = min(right, BUILD_LEFT + (prefix_width * visible + width - 1) // width)
        for y in range(bisect_left(self.y, BUILD_TOP), bisect_left(self.y, BUILD_TOP + 40)):
            row = self.y[y] - BUILD_TOP
            for x in range(bisect_left(self.x, BUILD_LEFT), bisect_left(self.x, right)):
                col = self.x[x] - BUILD_LEFT
                alpha = mask.getpixel((col * width // visible, row)) if col < visible else 0
                base = background.getpixel((col, row))
                expected = tuple((c * (255 - alpha) + ink * alpha) // 255 for c in base)
                # RGB565 can lose up to about eight intensity levels per channel.
                if any(abs(a - b) > 9 for a, b in zip(self.pixel(x, y), expected, strict=True)):
                    wanted = value if date is not None else label
                    raise AssertionError(f"Splash version pixels differ from {wanted!r} at ({x}, {y})")


@lru_cache(maxsize=1)
def version_background(panorama):
    if panorama:
        return artwork().crop((BUILD_LEFT, BUILD_TOP, HINT[0], BUILD_TOP + 40))
    with Image.open(MOCKUP) as source:
        art = source.convert("RGB")
    clear_text(art, BUILD_FIELD)
    return art.crop((BUILD_LEFT, BUILD_TOP, HINT[0], BUILD_TOP + 40))


@lru_cache
def label_font(size):
    return ImageFont.truetype(str(ROOT / "vendor/liberation-sans/LiberationSans-Regular.ttf"),
                              size, layout_engine=ImageFont.Layout.BASIC)
