# QUAL-010 — Splash pixel checks can accept a different milestone

**Resolved in the combined debt qualification, 2026-12-05.** The exact
pixel check accepted the combined QEMU image's M40c splash with the pinned
build date 2026.12.05. It rejected M41c, M40d, and 2026.12.06 on the same
capture. Historical M35 and M36c captures also passed their correct
expectations and rejected single-character changes.

During M35 independent review the 1920×1080 service capture visibly read `Build M35 (2026.11.27)`. The same pixels satisfied expectations for M34, M36 and a different day. The checker counts bright pixels over the entire label. Matching the surrounding text can outweigh an incorrect character. Its date expectation also comes from the current workspace's generated version file, which can belong to a different build from the disk under test.

Use an expectation pinned to the tested build. Check that a correct capture passes and that changing one digit or subdivision suffix fails. Deferral is acceptable because the reviewer directly read the M35 capture and checked the packaged configuration independently.

[Pixel checker](../../tools/splash_pixels.py) · [M35 guest capture](../evidence/m35-review/service.png)
