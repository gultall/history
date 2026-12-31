# Combined M36 apps preview

The local `integration/m36-apps` branch combines M36c at `48d11008` with
the application trees from `preview/m36d` (`17f2d861`), `preview/m36e`
(`ce7168e9`), `preview/m36f` (`f56b2c1c`) and `preview/m36h`
(`04c80ec8`). Its configured version is **M36 Apps Preview**.

`just build-system` produced `build/ponderosa-system.img`. Ext4 readback
checked the four application executables, embedded command metadata,
launcher records, Screenshot's shell action and icon, and the exact
DejaVu Sans font and license bytes. `just run-system 4 1G` booted that
default image to the graphical desktop. A disposable copy exposed all
five entries in Programs and saved a screenshot to `/home/user`.

Installed QEMU guests used host KVM, four vCPUs, 1 GiB RAM and an 800 × 600
desktop. All checks used the combined production image.

- Image Viewer opened all five formats and recovered from a malformed PNG.
- Font Viewer opened DejaVu Sans from the installed catalog and rendered
  the grinning face at U+1F600. The original font comparison, editing,
  size, coverage, and invalid-file tests also passed with the larger
  catalog. [Emoji capture](dejavu-grinning-face.png)
- JSON Editor preserved comments, unrelated settings and ACLs. A real
  Editor window used the changed tab width. Strict JSON editing and denied
  saves passed.
- Calculator passed all three modes, pointer and keyboard operation and
  division-error recovery.
- Screenshot saved distinct complete desktop PNGs across two signed-in
  accounts. Both accounts reopened their captures in the Image Viewer
  shipped in the same image.

Formatting, configured Clippy and 131 focused host tests passed. The
physical ThinkPad Print Screen check remains open under DESKTOP-008.
[Debt record](../../debt/DESKTOP-008.md)
