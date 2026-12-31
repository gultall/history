# M36e preview qualification

The preview branch `m36e-preview` starts at accepted M36b
`1ddaa7cde33b83bf7a81c8621bef414ba63e10df`. It carries the native JSON
Editor in `bf4baad3` and the final application source in `58aed3b4`.
Official M36e integration and independent review follow acceptance of
M36c and M36d.

- `just --tempdir /tmp fmt` and `git diff --check` passed. The configured
  `just --tempdir /tmp lint` passed, and the final application source
  was additionally run through the same payload Clippy flags.
- `just --tempdir /tmp test-json-editor test-settings test-editor-buffer`
  passed 14, 7 and 3 tests respectively. The JSON Editor tests cover exact
  source preservation, nested typed edits, comments around deletion,
  invalid input, decoded duplicate keys, 8192 levels of nesting, allocation
  failure in the shared backing buffer and shared menu behavior.
- The production system build and packaging checks passed with
  `SOURCE_DATE_EPOCH=1795737600 python3 tools/ponderosa.py build --system --system-image build/ponderosa-m36e-final.img`.
  SHA-256 `c8ba2bcbdae4a12b52e597c495779b8ca586436dbbe4b02a6f6692bcad17c38c`.
  The packaged `/etc/version.jsonc` matched the authoritative configuration,
  and direct framebuffer inspection read **Build M36e (2026.11.27)**.
  QUAL-010 remains open. [Boot splash](version.png)
- `just --tempdir /tmp qualify-m36e build/ponderosa-m36e-final.img ENROLLED build/m36e-guest-verified`
  passed using QEMU 11.1.3 on the host KVM device with four vCPUs, an 800×600
  desktop and a disposable installed data disk. Sandbox KVM access was
  unavailable and the escalated host device check passed. The enrolled M33
  Alice fixture had SHA-256
  `17f4cb6cf3ead9f5fba5fb06d193ff4bab99f35cae02eaeab3015b475fbcf32c`.
  [Guest serial](desktop.log.gz)

The guest launched the app from Menu search and exercised pointer
selection, nested expansion, keyboard edits and Tree actions. It rejected
a malformed file and invalid numeric input. Saving the changed
`tab_width` preserved the comments and all unrelated preference bytes.
Reopening text Editor placed a character after the new eight-column tab.
The strict JSON scenario toggled a boolean, inserted a number, added a
member, renamed a key, removed a subtree, canceled a separate removal and
verified the resulting nested objects, array and null values on disk.
Offline readback confirmed the original ACL on the replacement. Denied
and symlink-target saves left original bytes and the link intact, and the
home directory contained no staged file. Canceling close retained the
window and pending edits.
[Preference](commented-preference.png) · [Invalid number](invalid-number-edit.png) ·
[Strict tree](row-7-selected.png) · [Denied save](denied-save.png) ·
[Reopened text Editor](editor-reopened.png)

Save authority, ownership, competing writers and file identity are
documented in the implementation contract. The existing syscall reference
and C/Rust wrappers still describe the used interfaces. This milestone has
no hardware-specific criterion. The preview was exercised on KVM.
[Implementation](../../../docs/M36e-IMPLEMENTATION.md)
