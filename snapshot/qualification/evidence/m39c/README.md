# M39c implementation evidence

The [Terminal Settings follow-up](terminal-settings/README.md) records the
updated preference location and qualification for the follow-up runtime.
The [Editor Settings follow-up](editor-settings/README.md) records the
tab-width dialog. The [shared textbox follow-up](textboxes/README.md)
records selection and context-menu actions. The [Clipboard Viewer
follow-up](clipboard-viewer/README.md) records the separate preferences app,
two-pane viewer, and latest runtime qualification.

The production runtime under test is `3cd507c6e79724f92be731c7bc8ab658934e84d7`.
The accepted M39b tag points to `363f64c529eba04eb9a0a1cdff2ae91065e09ee6`.
The M39b disk fingerprint matches the prior qualification of runtime
`7079cab99ed8bb18f585741d285b7e26ba74ac92`. The commits from that runtime to the
accepted tag change review, handoff, evidence, and debt records.
[Image fingerprints](images.sha256) · [M39b disk evidence](../m39b/fixup/boot-summary.json)

## Boot time and version

Five fresh interleaved KVM boots per image used installed mode, identical
enrolled data with automatic login disabled, four vCPUs, 1 GiB of RAM,
and the same OVMF image. Median time from resume to graphical sign-in was
**9,323.1 ms for M39b** and **9,355.3 ms for M39c**, up **32.2 ms (0.35%)**.
The qualification command returned `within_threshold`.
[Summary](boot-summary.json) · [Ten individual timing, serial and stderr records](boot-runs.tar.gz)

The final production image showed **Milestone 39c** on the splash and reported
**0.39.3** through both release commands. The installed Unicode output check
read a split scalar from two ordinary `cat` writes, compared malformed input
to a known replacement glyph, and verified the ANSI colors.
[Splash](version.png) · [`fetch`](fetch.txt) · [`/sys/summary`](sys-summary.json) ·
[Terminal raster check](utf8-output.png)

## Implementation qualification

- `just fmt`, `just lint`, and the production system build passed. The curated
  set `just test-window-policy test-editor-buffer test-paint test-font-viewer
  test-file-manager test-terminal-grid test-shell-rust` passed 204 checks.
  File Manager and shell tests were repeated after the destination-view and
  interactive prompt changes.
- Two independently launched Editors copied and cut selections through their
  Edit menus and saved the pasted text. Font Viewer copied a mapped Ω through
  Edit. The installed Terminal displayed Ω before EOF while plain `cat` was
  still waiting. A redirected `cat` and Editor each saved the same two UTF-8 bytes.
  Clipboard Preferences saved both the history count and the Terminal option,
  dropped an entry, and cleared history before a no-op paste in Editor.
  [Mapped glyph](omega-mapped.png) · [Live echo](omega-echo.png) ·
  [Redirected bytes](omega-cat.txt) · [Editor bytes](omega-editor.txt) ·
  [Clipboard Preferences](preferences-clipboard.png) · [Saved overrides](settings.json)
- The installed File Manager workflow copied a file with spaces, preserved
  the source after copy, presented the path-bearing collision dialog, and
  moved a directory after confirmation. Find returned two equal basenames
  and the second result pasted the exact full path into Editor.
  [Collision dialog](copy-collision.png) · [Find menu](find-context.png) · [Saved path bytes](find-path.txt)
- Image Viewer copied the decoded alpha image and exited. Terminal rejected
  the image as a text paste and accepted a subsequent command. Paint pasted
  the original 3×2 image onto white and matched all six expected composited
  pixels. One Undo restored every saved pixel to white.
  [Terminal rejection](terminal-rejects-image.png) · [Paint paste](pasted.png) · [Undo](undone.png)
- An opt-in `PONDEROSA_M19B_TESTS=1` image exercised a hosted paste with a
  6 KiB payload and bounded staging, validated failed user copies and admission
  errors, and checked ordinary input ordering across foreground handoff.
  [Native probe witness](paste-probe.txt)

The file and image demonstrations ran on runtime `c46cb599`. The subsequent
runtime commit changed only interactive `cat` buffering and its documentation.

The focused runs used Linux KVM. No physical hardware was tested. The wider
design matrix remains for independent qualification, including full-budget
timing and peak memory, adversarial protocol and allocation faults, trusted
prompt and lock interleavings, graphical `runas` clipboard transfers,
additional Paint selection and text interactions, and cross-volume file
transfer failure cases.
