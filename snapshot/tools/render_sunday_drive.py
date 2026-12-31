#!/usr/bin/env python3
"""Render the shared Car Kit sprites and the Sunday Drive launcher icon."""

from math import ceil, floor, sqrt
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]
MODELS = ROOT / "vendor/kenney-car-kit/Models/OBJ format"
ART = ROOT / "config/car-kit"
VEHICLES = ("sedan-sports", "taxi", "police", "ambulance", "firetruck",
            "truck-flat", "delivery", "kart-oopi")
SIZE = 48
SAMPLES = 4


def mesh(name):
    vertices, uv, triangles = [], [], []
    for line in (MODELS / f"{name}.obj").read_text().splitlines():
        fields = line.split()
        if not fields:
            continue
        if fields[0] == "v":
            vertices.append(tuple(map(float, fields[1:4])))
        if fields[0] == "vt":
            uv.append(tuple(map(float, fields[1:3])))
        if fields[0] == "f":
            corners = [tuple(int(i) - 1 for i in field.split("/")[:2])
                       for field in fields[1:]]
            triangles.extend((corners[0], a, b) for a, b in zip(corners[1:], corners[2:]))
    return vertices, uv, triangles


def render(name, texture):
    vertices, uv, triangles = mesh(name)
    size = SIZE * SAMPLES
    low_x, low_z = (min(v[i] for v in vertices) for i in (0, 2))
    high_x, high_z = (max(v[i] for v in vertices) for i in (0, 2))
    center_x, center_z = (low_x + high_x) / 2, (low_z + high_z) / 2
    scale = size * (0.80 if name == "kart-oopi" else 0.91) / max(high_x - low_x, high_z - low_z)
    points = [(size / 2 + (x - center_x) * scale,
               size / 2 - (z - center_z) * scale, y) for x, y, z in vertices]
    image = Image.new("RGBA", (size, size))
    pixels = image.load()
    heights = [-1e9] * (size * size)
    for triangle in triangles:
        (ax, ay, ah), (bx, by, bh), (cx, cy, ch) = [points[i] for i, _ in triangle]
        denominator = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy)
        if abs(denominator) < 0.00001:
            continue
        (au, av), (bu, bv), (cu, cv) = [uv[i] for _, i in triangle]
        # A directional light gives tilted faces a different shade from the roof.
        dx, dy, dz = bx - ax, by - ay, (bh - ah) * scale
        ex, ey, ez = cx - ax, cy - ay, (ch - ah) * scale
        nx, ny, nz = dy * ez - dz * ey, dz * ex - dx * ez, dx * ey - dy * ex
        if nz < 0:
            nx, ny, nz = -nx, -ny, -nz
        light = 0.71 + 0.29 * max(0.0, (nz - 0.45 * nx - 0.3 * ny)
                                  / sqrt(nx * nx + ny * ny + nz * nz))
        for y in range(max(0, floor(min(ay, by, cy))), min(size, ceil(max(ay, by, cy)))):
            for x in range(max(0, floor(min(ax, bx, cx))), min(size, ceil(max(ax, bx, cx)))):
                px, py = x + 0.5 - cx, y + 0.5 - cy
                a = ((by - cy) * px + (cx - bx) * py) / denominator
                b = ((cy - ay) * px + (ax - cx) * py) / denominator
                c = 1 - a - b
                h = a * ah + b * bh + c * ch
                index = y * size + x
                if min(a, b, c) < -1e-7 or h <= heights[index]:
                    continue
                heights[index] = h
                u, v = a * au + b * bu + c * cu, a * av + b * bv + c * cv
                tx = min(texture.width - 1, max(0, int(u * texture.width)))
                ty = min(texture.height - 1, max(0, int((1 - v) * texture.height)))
                pixels[x, y] = tuple(min(255, round(k * light)) for k in texture.getpixel((tx, ty))) + (255,)
    if name == "truck-flat":
        # Add the boom and hook that identify the flatbed as the game's tow truck.
        pen = ImageDraw.Draw(image)
        pen.line([(size // 2, size * 46 // 100), (size // 2, size * 84 // 100)],
                 fill="#252e36", width=17)
        pen.line([(size // 2, size * 46 // 100), (size // 2, size * 84 // 100)],
                 fill="#f4bc55", width=9)
        pen.arc((size // 2 - 9, size * 82 // 100, size // 2 + 9, size * 92 // 100),
                0, 270, fill="#ede8ce", width=5)
    # Accent the two ends where the silhouettes are small on the toy table.
    pen = ImageDraw.Draw(image)
    front, rear = image.getbbox()[1::2]
    for row, color in ((front + 8, "#fff0bb"), (rear - 9, "#f74b38")):
        occupied = [x for x in range(size) if pixels[x, row][3]]
        if occupied:
            left, right = occupied[0], occupied[-1]
            inset = (right - left) // 5
            for x in (left + inset, right - inset):
                pen.rounded_rectangle((x - 5, row - 3, x + 5, row + 3),
                                      radius=2, fill=color)
    return image.resize((SIZE, SIZE), Image.Resampling.LANCZOS)



def sports_car(rally):
    """Original faceted toy cars, facing north like the Car Kit models."""
    image = Image.new("RGBA", (SIZE * SAMPLES, SIZE * SAMPLES))
    pen = ImageDraw.Draw(image)
    if rally:
        shadow, body, sun, roof = "#133977", "#225ed1", "#518efb", "#326ee5"
        shell = [(53, 21), (63, 11), (129, 11), (139, 21), (147, 61),
                 (145, 157), (136, 179), (56, 179), (47, 157), (45, 61)]
        hood = [(54, 27), (64, 13), (128, 13), (138, 27), (130, 62), (62, 62)]
        glass = [(62, 63), (130, 63), (123, 88), (69, 88)]
        cabin = [(69, 89), (123, 89), (125, 122), (67, 122)]
        rear = [(67, 123), (125, 123), (134, 145), (58, 145)]
    else:
        shadow, body, sun, roof = "#831f20", "#d63429", "#ff6c45", "#ed5033"
        shell = [(45, 43), (56, 20), (74, 12), (118, 12), (136, 20), (147, 43),
                 (143, 70), (148, 127), (152, 156), (140, 177), (52, 177),
                 (40, 156), (44, 127), (49, 70)]
        hood = [(57, 25), (75, 13), (117, 13), (135, 25), (123, 78), (69, 78)]
        glass = [(67, 78), (125, 78), (119, 103), (73, 103)]
        cabin = [(73, 104), (119, 104), (125, 123), (67, 123)]
        rear = [(67, 124), (125, 124), (134, 153), (58, 153)]

    for x in (40, 135):
        for y in (34, 134):
            pen.rounded_rectangle((x, y, x + 17, y + 27), 5, "#212a33")
    pen.polygon(shell, fill=shadow)
    pen.polygon([(51, 45), (62, 22), (130, 22), (143, 45), (139, 151),
                 (129, 168), (63, 168), (53, 151)], fill=body)
    pen.polygon(hood, fill=sun)
    pen.polygon([hood[0], hood[-1], (96, hood[-1][1]), (96, 13), hood[1]], fill=body)
    pen.polygon([glass[0], glass[3], cabin[3], rear[-1], (54, rear[-1][1] - 7)],
                fill="#293945")
    pen.polygon([glass[1], glass[2], cabin[2], rear[2], (138, rear[2][1] - 7)],
                fill="#26333e")
    pen.polygon(glass, fill="#253c52")
    pen.polygon([glass[0], glass[1], (glass[1][0] - 3, glass[1][1] + 9),
                 (glass[0][0] + 3, glass[0][1] + 15)], fill="#6e9bb3")
    pen.polygon(cabin, fill=roof)
    pen.line([cabin[0], cabin[1]], fill=sun, width=3)
    pen.polygon(rear, fill="#304451")
    if rally:
        pen.polygon([(81, 40), (111, 40), (107, 54), (85, 54)], fill=shadow)
        pen.rectangle((85, 40, 107, 44), fill="#182b42")
        pen.rectangle((54, 155, 138, 165), fill=shadow)
        pen.rounded_rectangle((50, 150, 142, 158), 2, fill=sun)
    else:
        pen.line([(96, 22), (96, 68)], fill="#f7804f", width=3)
        pen.line([(66, 162), (126, 162)], fill=shadow, width=5)
    for x in (56, 122):
        pen.polygon([(x, 21), (x + 14, 25), (x + 14, 33), (x, 29)], fill="#fff0bb")
    for x in ((56, 121) if rally else (57, 72, 111, 126)):
        pen.rectangle((x, 166, x + (14 if rally else 8), 172), fill="#ff4138" if rally else "#ff9760")
    return image.resize((SIZE, SIZE), Image.Resampling.LANCZOS)

def boat():
    """Original overhead runabout, with a red hull and blue wraparound windshield."""
    image = Image.new("RGBA", (192, 192))
    pen = ImageDraw.Draw(image)
    # The outboard sits beyond the squared-off stern.
    pen.rounded_rectangle((81, 150, 111, 184), 6, "#243145")
    pen.rounded_rectangle((85, 157, 107, 179), 4, "#566270")
    pen.polygon([(96, 5), (122, 26), (140, 60), (145, 96), (136, 165),
                 (56, 165), (47, 96), (52, 60), (70, 26)], "#9f3232")
    pen.polygon([(96, 5), (122, 26), (140, 60), (145, 96), (134, 155),
                 (58, 155), (47, 96), (52, 60), (70, 26)], "#ec5341")
    pen.polygon([(96, 5), (96, 85), (47, 96), (52, 60), (70, 26)], "#ff8461")
    pen.polygon([(96, 17), (116, 36), (132, 67), (136, 96), (128, 149),
                 (64, 149), (56, 96), (60, 67), (76, 36)], "#fff3d5")
    pen.polygon([(96, 17), (116, 36), (132, 67), (96, 57)], "#e6d5b8")
    pen.polygon([(96, 26), (106, 43), (86, 43)], "#dc4933")
    pen.polygon([(64, 75), (96, 56), (128, 75), (122, 139), (70, 139)], "#223949")
    pen.polygon([(64, 75), (96, 56), (128, 75), (125, 99), (96, 86),
                 (67, 99)], "#38718a")
    pen.polygon([(68, 76), (96, 60), (96, 82), (71, 93)], "#77c5d1")
    for x in (73, 99):
        pen.rounded_rectangle((x, 102, x + 20, 122), 4, "#cd803d")
        pen.rounded_rectangle((x, 112, x + 20, 126), 4, "#ffc370")
    return image.resize((SIZE, SIZE), Image.Resampling.LANCZOS)


def roadblock():
    """Original red A-frame with two striped reflective boards."""
    image = Image.new("RGBA", (192, 192))
    pen = ImageDraw.Draw(image)
    pen.rectangle((28, 150, 164, 164), "#8e2926")
    pen.rectangle((28, 148, 164, 156), "#e64337")
    for x in (30, 162):
        pen.rounded_rectangle((x - 9, 12, x + 9, 173), 5, "#982622")
        pen.rectangle((x - 9, 19, x + 5, 166), "#e63e30")
        pen.rounded_rectangle((x - 16, 162, x + 16, 177), 3, "#442f33")
        pen.rectangle((x - 16, 157, x + 16, 168), "#c22b24")
        pen.rounded_rectangle((x - 8, 12, x + 7, 28), 4, "#ff7360")
    for y in (36, 100):
        pen.rectangle((6, y - 3, 186, y + 42), "#52373a")
        pen.rectangle((8, y, 184, y + 36), "#fff9e9")
        pen.rectangle((8, y + 32, 184, y + 37), "#bac4c8")
        for x in range(10, 176, 44):
            pen.polygon([(x, y + 31), (x + 21, y + 31), (x + 41, y),
                         (x + 20, y)], "#f87b0d")
        for x in (19, 173):
            pen.ellipse((x - 3, y + 12, x + 3, y + 18), "#64524b")
    return image.resize((SIZE, SIZE), Image.Resampling.LANCZOS)


def main():
    with Image.open(MODELS / "Textures/colormap.png") as source:
        texture = source.convert("RGB")
    sprites = [render(model, texture) for model in VEHICLES]
    sprites.extend((sports_car(rally=True), sports_car(rally=False)))
    (ART / "vehicles.rgba").write_bytes(b"".join(sprite.tobytes() for sprite in sprites))
    (ART / "boat.rgba").write_bytes(boat().tobytes())
    (ART / "roadblock.rgba").write_bytes(roadblock().tobytes())
    icon = Image.new("RGBA", (64, 64))
    draw = ImageDraw.Draw(icon)
    draw.rounded_rectangle((2, 2, 61, 61), 14, fill="#486a48")
    draw.rounded_rectangle((15, 3, 48, 60), 8, fill="#555651")
    for y in (7, 20, 44, 55):
        draw.line((31, y, 31, y + 4), fill="#ffe19a", width=2)
    icon.alpha_composite(sprites[0].rotate(-18, Image.Resampling.BICUBIC), (8, 8))
    icon = icon.resize((24, 24), Image.Resampling.LANCZOS).quantize(colors=48)
    icon.save(ROOT / "config/icons/sunday-drive.png", optimize=True)


if __name__ == "__main__":
    main()
