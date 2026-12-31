# FreeType 2.15.0

The archive is the unchanged upstream Git tag `VER-2-15-0`. Its SHA-256 is
`87c7f1f8699b91e89f773f7dcfa505b044e1dae67f62a55d4e29c3afdcac4fb8`.
[Upstream tag](https://github.com/freetype/freetype/tree/VER-2-15-0)

Portions of this software are copyright © 2026 The FreeType Project
(https://freetype.org). All rights reserved. Gultall uses the FreeType License
and distributes its text in `FTL.TXT` alongside the font in the runtime image.
The archive retains the upstream license and source notices.

The Gultall port configuration and freestanding platform functions live in
`payloads/lib/freetype`. The build selects the base, TrueType, SFNT and smooth
components only. It verifies the archive digest and builds entirely offline.
