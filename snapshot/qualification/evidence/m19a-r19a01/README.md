# R19A-01 correction evidence

Source tested is `15936cc0539abea16779e52e3335911c0a280438`.
The new compile guard rejected the effective TrueType interpreter, subpixel
hinting and COLRv1 options when compiled against the old port header from
`b232ba4`. With the corrected header, Clang's macro inventory showed all six
public and derived options absent and the guarded shim compiled.

`llvm-nm --defined-only` found neither `TT_RunIns` nor `TT_New_Context` in
the normal build's TrueType object, compositor ELF or surfacedemo ELF. Both
payloads retained their linked `FT_Render_Glyph`.

`just qualify-m19a` rebuilt and passed all five QEMU 11.1.3 boots at 128 MiB.
The normal one- and four-CPU runs exercised the picker, visibly distinct
faces and three sizes, antialiasing, missing glyphs and the exact version
splash. The four-CPU error, override and fallback profiles repeated the
VFS and allocation failure checks, kept a previous specimen after a failed
font selection and observed unchanged app defaults across chrome settings.
[Normal one CPU](normal-1.json) · [Normal four CPUs](normal-4.json) ·
[Errors](errors-4.json) · [Override](override-4.json) · [Fallback](fallback-4.json) ·
[Specimen](specimen.png) · [Splash](splash.png)

The packaged version matched the configuration byte for byte, and
`just fmt`, `just lint` and `git diff --check` passed. The reviewer
is handling the corrected normal image's desktop regressions.
