# JetBrains Mono NL source assets

JetBrains Mono NL Regular, Bold, Italic and Bold Italic, release v2.304:
https://github.com/JetBrains/JetBrainsMono/tree/v2.304/fonts/ttf

Copyright 2020 The JetBrains Mono Project Authors. Distributed under the SIL
Open Font License 1.1; see the unmodified `OFL.txt`. Gultall retains the original
font files/names. Its private generated coverage masks are not installed as a
modified TTF or offered as an independently named font family.

`tools/generate_terminal_font.py` pins both source SHA-256 values and the
Pillow 12.3.0 / FreeType 2.14.3 rasterizer. It is invoked by `core/build.rs` for
host and kernel builds. BASIC layout, 14 px, grayscale, x=2 and baseline y=13,
12x16 cell, printable ASCII 32–126, one glyph per cell, no ligatures. The build
fails on a source/tool mismatch or glyph clipping/missing coverage. Generation
needs Python with those pinned versions; subsequent generation requires no network.

Editor uses the Italic and Bold Italic files directly. Their upstream SHA-256
digests are recorded below.

| Face | SHA-256 |
| --- | --- |
| Italic | `c7392a134293e1af1d36fbf04940dd844f632afbf97f8325d1591d3af5096cb8` |
| Bold Italic | `6c2716f2e85101f4109a8c16916061eb38176b3b10342834858d6221ec2fda1b` |

The original early-boot and diagnostic bitmap font is unchanged.
