# M36d three-pane preview

The screenshot shows the installed app on QEMU/KVM after jumping to Emoticons
with DejaVu Sans selected. The glyph grid starts at U+1F600.

`just build-system` produced the default image, which booted with **M36 Apps
Preview**. The installed font files and both app settings files matched the
packaged sources byte for byte.

The Font Viewer probe exercises the three independent scrollbars, wheel and
keyboard navigation, named and hexadecimal jumps, font comparison, specimen
editing and sizing, missing and mapped glyphs, malformed-font recovery and
launch from Terminal. The app font probe checks raster output from Editor and
Terminal using a personal DejaVu Sans Mono override, then repeats with invalid
font paths and faces to check the JetBrains Mono NL fallback.

Both probes use an enrolled guest with a matching boot image and disposable
copies of the default system image:

```bash
just qualify-m36d build/ponderosa-system.img ENROLLED_BOOT_IMG OUTPUT --version-label 'M36 Apps Preview' --emoji
just qualify-app-fonts build/ponderosa-system.img ENROLLED_BOOT_IMG OUTPUT
just qualify-app-fonts build/ponderosa-system.img ENROLLED_BOOT_IMG FALLBACK_OUTPUT --invalid
```

Both guest probes passed on QEMU/KVM, including the invalid settings run.
Formatting, Clippy and 36 focused Rust tests passed. Physical hardware was
not exercised for this preview.
