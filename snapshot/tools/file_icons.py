"""Draw the original 32px MIME gallery artwork at File Manager list size."""
from pathlib import Path

from PIL import Image, ImageDraw

OUTPUT = Path(__file__).resolve().parents[1] / "config/icons/files"

# Each row is a five-bit mask. Keep one clear column between glyphs.
GLYPHS = {
    "A": [14, 27, 27, 31, 27, 27, 27],
    "D": [30, 27, 27, 27, 27, 27, 30],
    "F": [31, 24, 24, 30, 24, 24, 24],
    "G": [15, 24, 24, 23, 19, 27, 14],
    "I": [31, 4, 4, 4, 4, 4, 31],
    "J": [15, 3, 3, 3, 3, 27, 14],
    "L": [24, 24, 24, 24, 24, 24, 31],
    "M": [17, 27, 31, 21, 17, 17, 17],
    "P": [30, 27, 27, 30, 24, 24, 24],
    "S": [15, 24, 24, 14, 3, 3, 30],
    "T": [31, 4, 4, 4, 4, 4, 4],
    "U": [27, 27, 27, 27, 27, 27, 14],
    "Y": [17, 17, 10, 4, 4, 4, 4],
    "{": [7, 12, 12, 24, 12, 12, 7],
    "}": [28, 6, 6, 3, 6, 6, 28],
}

# ID, badge, shadow, face, highlight.
PALETTE = [
    ("lua", "LUA", "#202261", "#4645ba", "#9dafff"),
    ("python", "PY", "#144065", "#19649c", "#ffd04a"),
    ("javascript", "JS", "#754004", "#ffcd32", "#fff08a"),
    ("pdf", "PDF", "#77192b", "#c82e40", "#ff9791"),
    ("json", "{ }", "#175249", "#087368", "#65dfb7"),
    ("markdown", "MD", "#303c54", "#455c83", "#b0d6fa"),
    ("font", "TTF", "#572270", "#883a9c", "#f2abff"),
    ("image", "IMG", "#1b5434", "#26804d", "#9be68e"),
]


def draw(name, label, edge, face, light):
    image = Image.new("RGBA", (32, 32))
    pen = ImageDraw.Draw(image)
    pen.polygon([(7, 3), (21, 3), (28, 10), (28, 31), (7, 31)], "#08182754")
    pen.polygon([(5, 1), (20, 1), (27, 8), (27, 29), (5, 29)], "#f6fbff", "#233752")
    pen.line([(6, 28), (26, 28), (26, 9)], "#acc5db")
    pen.polygon([(20, 2), (26, 8), (20, 8)], "#b6d6f2", "#395574")
    pen.line([(21, 9), (25, 9)], "#c5d5e5")
    if name in ("lua", "python", "javascript", "json"):
        for x, direction in [(8, 1), (18, -1)]:
            pen.line([(x + direction * 2, 6), (x, 8), (x + direction * 2, 10)], edge)
        pen.line([(14, 5), (12, 11)], edge)
        pen.line([(9, 13), (22, 13)], "#a2b5c9")
    elif name == "image":
        pen.ellipse((9, 5, 12, 8), "#ed9e17")
        pen.polygon([(8, 13), (15, 6), (19, 11), (21, 10), (24, 13)], face)
    elif name == "font":
        pen.polygon([(8, 13), (12, 5), (14, 5), (18, 13), (16, 13), (13, 7), (10, 13)], face)
        pen.line([(10, 11), (16, 11)], edge)
    else:
        for y, end in [(5, 16), (8, 16), (11, 23), (14, 20)]:
            pen.line([(9, y), (end, y)], "#7790ab")
    pen.rounded_rectangle((2, 15, 24, 26), radius=2, fill=face, outline=edge)
    pen.line([(4, 16), (22, 16)], light)
    ink = "#302509" if name == "javascript" else "white"
    for index, char in enumerate(label):
        if char == " ":
            continue
        x = 14 - len(label) * 3 + index * 6
        for y, row in enumerate(GLYPHS[char]):
            for bit in range(5):
                if row & (16 >> bit):
                    pen.point((x + bit, y + 18), ink)
    image.save(OUTPUT / f"file-{name}.png")


if __name__ == "__main__":
    OUTPUT.mkdir(exist_ok=True)
    for entry in PALETTE:
        draw(*entry)
