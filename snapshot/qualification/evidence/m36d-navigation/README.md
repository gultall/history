# M36d two-pane and Unicode navigation

`just build-system` produced the combined preview at
`build/ponderosa-system.img`. The default image was verified with an
installed QEMU/KVM guest using four vCPUs, 1 GiB RAM and an 800 × 600
desktop. The demonstration opened the Unicode menu with the pointer,
selected Greek and Coptic, scrolled down and up in the glyph grid, and
used Page Down and Page Up with grid focus. Entering **Emoticons** in
the jump field reached DejaVu Sans at U+1F600, which the grid rendered
and marked as mapped. [Unicode picker](unicode-block-picker.png) ·
[Emoticons in the two-pane viewer](dejavu-grinning-face.png)

The same run compared the bundled UI and monospace fonts from the left pane,
edited sample text, changed its size, selected mapped and missing glyphs,
recovered from malformed input and opened a font by path from Terminal.
The installed font preference matched its original bytes. Formatting,
configured Font Viewer Clippy checks and 14 focused tests passed.

```sh
just qualify-m36d build/ponderosa-system.img ENROLLED OUTPUT --version-label 'M36 Apps Preview' --emoji
```
