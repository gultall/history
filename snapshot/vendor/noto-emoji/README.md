# Gultall color emoji atlas

The atlas contains 3,953 24 × 24 straight-alpha RGBA images. The inputs are
the Apache-2.0 SVG artwork under `svg/` from [Noto Emoji v2.051] and the
public-domain or copyright-exempt region flags identified by the upstream
flag notice. Preserve `ARTWORK-LICENSE`, `FLAGS-LICENSE`, and
`UNICODE-LICENSE` with the derived files. The catalog is derived from the
Unicode 17 `emoji-test.txt` and `emoji-variation-sequences.txt` files.

To regenerate, check out Noto commit `8998f5dd683424a73e2314a8c1f1e359c19e8742`
with `svg/` and `third_party/region-flags/png/`, download the two pinned
Unicode input files, and run the generator. It checks the commit and input
hashes, rasterizes the SVG images with `rsvg-convert`, and fits the flagged
regions' PNGs with Pillow. The shipping atlas was generated with librsvg
2.63.4 and Pillow 12.3.0. Normal image builds use the generated files offline.

```sh
python3 tools/generate_emoji_atlas.py \
    NOTO_CHECKOUT emoji-test.txt emoji-variation-sequences.txt vendor/noto-emoji
```

An entry is supported when it has a Unicode 17 catalog record and the pinned
artwork includes the corresponding image. The 16-byte atlas header identifies
the format, entry count, and first eight bytes of the artwork SHA-256. Entries
follow in catalog ID order. The catalog uses one-based artwork IDs and has
separate, sorted presentation aliases. Input forms keep their original bytes.

[Noto Emoji v2.051]: https://github.com/googlefonts/noto-emoji/releases/tag/v2.051
