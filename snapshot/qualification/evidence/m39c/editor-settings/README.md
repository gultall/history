# Editor Settings follow-up

The production runtime is `4f1f1724c208d4459e1140f18f1baa6a8edd73c2`.
[Image fingerprints](images.sha256)

**App → Settings** opens an Editor-owned dialog with the current tab width
selected. The field accepts 1–32 columns. **Use inherited** loads the
system or machine value into the draft. **OK** saves the draft to the
existing personal settings and updates the open document's layout.
**Cancel** or Escape discards the draft. Editor continues to store tab
characters in the document. The existing command-line settings interface
and syscall and SDK contracts are unchanged.

The production build, formatting, Clippy, and `just test-editor-buffer
test-window-policy` passed. The installed KVM workflow verified that the
App menu closes when the dialog opens, an out-of-range width stays in the
dialog with a validation message, Escape preserves the current width,
saving 8 updates an existing tab and writes the personal preference, and
**Use inherited** removes the override and restores the four-column layout.

[Editor Settings](editor-settings-saved.png) ·
[Validation](editor-settings-invalid.png) ·
[Inherited value](editor-settings-inherited.png) ·
[Saved preference](editor-saved-width.jsonc) ·
[Removed override](editor-inherited-width.jsonc)

Five matched installed KVM boots per image used identical enrolled data,
four vCPUs, 1 GiB of RAM, and the same OVMF firmware. Median time to graphical sign-in was **9,342.8 ms for M39b** and **9,388.6 ms for M39c**, up **45.8 ms (0.49%)**, within threshold.
[Boot summary](boot-summary.json) · [Individual boots](boot-runs.tar.gz)
