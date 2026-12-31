#!/usr/bin/env python3
"""Build the vendored card decks from the upstream artwork (see vendor/playing-cards)."""

import argparse
from pathlib import Path

from PIL import Image, ImageOps

SIZE = (96, 144)
SUITS = ("hearts", "diamonds", "clubs", "spades")
RANKS = ("ace", *map(str, range(2, 11)), "jack", "queen", "king")


def pack_face(path):
    with Image.open(path) as source:
        image = source.convert("RGBA")
    paper = Image.new("RGBA", image.size, "white")
    paper.alpha_composite(image)
    face = ImageOps.pad(paper.convert("RGB"), SIZE, Image.Resampling.LANCZOS, "white")
    indexed = face.quantize(colors=256, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE)
    return bytes(indexed.getpalette()).ljust(768, b"\0") + indexed.tobytes()


def pack(directory, name, faces):
    (directory / f"{name}.deck").write_bytes(b"".join(map(pack_face, faces)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("french", type=Path, help="checkout of the French deck's Git repository")
    parser.add_argument("neapolitan", type=Path, help="Neapolitan images named 01.jpg to 40.jpg")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    french = args.french / "png cards"
    backs = french / "card backs"
    args.output.mkdir(parents=True, exist_ok=True)
    pack(args.output, "french", [
        *(french / "card fronts" / suit / f"{rank} of {suit}.png" for rank in RANKS for suit in SUITS),
        backs / "card back blue.png",
    ])
    pack(args.output, "neapolitan", [
        *(args.neapolitan / f"{suit * 10 + rank:02}.jpg" for rank in range(1, 11) for suit in range(4)),
        backs / "card back red.png",
    ])


if __name__ == "__main__":
    main()
