# M12c implementation evidence

For independent review; no acceptance or physical qualification is claimed.
Accepted base is `68c607a4d1451028a2dab46ef53f25a06bad8fde` (M12b).
Implementation commits are `8feb584` and `4dacac6`. Final qualification started
with a clean tree at `4dacac6`; subsequent changes are evidence/handoff only.
[source.json](source.json) records the changed-source hashes.

`just qualify-m12c` passed all five scenarios on one and four CPUs, 128 MiB.
See [qualification output](qualification.log), per-case serial logs and results
under `cpu1/` and `cpu4/`, and losslessly converted framebuffer PNGs. Each result
records the actual QEMU command, image SHA256 and packaged version-byte SHA256.
The saved service JSONC files reproduce each scenario. The host never supplies
startup events: it runs the image, pauses/captures it and compares native pixels.

- `delayed`: a real C service spawns a child, tests the production report ABI,
  reads `/etc/version.jsonc` through ordinary filesystem calls, reports a stage,
  sleeps to a five-second guest monotonic deadline, then exits successfully.
  Init keeps the splash until completion. A Rust startup service uses its public
  wrapper. An ordinary grandchild is denied report authority. A retained service
  checks that valid reports return EALREADY after overall completion.
- `failure`: the delayed service reports failure then exits 9. Init reports
  startup failure and its critical exit generates a kernel fatal diagnostic.
  The failure capture contains `INIT_FATAL`; no completion transition occurred.
- `alternate`: input label `Milestone 12c version probe` appears in exact splash
  pixels. Guest FNV checksum of packaged bytes agrees with the source snapshot.
- `invalid`: input has an escaped newline in its label. `Version unknown` pixels
  and `VERSION ERROR` diagnostics are verified; invalid raw bytes remain packaged.
- `missing`: absent input packages empty bytes. The same explicit unknown/error
  behavior is verified, including the guest checksum of the empty file.

All waiting captures verify the exact version glyphs and the last fully committed
stage glyphs against the kernel font. Stage drawing is deliberately preemptible;
QMP can stop mid-update, so the harness retries a capture until the pixels match
a committed event. This does not advance guest progress or invent a stage.
Failure captures verify a real console `INIT_FATAL` glyph sequence; successful
captures verify the actual console transition marker. The one-CPU waiting and
failure screenshots were also visually inspected.

`tools/qualify_m12c.py` restores the environment and builds normal M12c in a
`finally` block. The authoritative `config/version.jsonc` remains `Milestone 12c`.
Version and stage bounds are display-label bounds; there is no service-count cap.

[tests.log](tests.log): `just test` passed 23 core Rust and 39 Python tests,
including reserved-artwork scrolling/padding, service schema and version parsing.
[fmt.log](fmt.log): `just fmt` passed.
[lint.log](lint.log): `just lint` passed all configured Clippy variants and payload
builds with warnings denied. No additional Python dependencies were introduced.

Initial development attempts exposed a test executable-path length typo and a
capture taken mid-stage update; both were corrected before the final clean-source
run. An initial sandbox QMP attempt failed to bind a local socket before guest
execution; authorized QMP runs supplied the recorded evidence. No guest failure
was hidden by those harness corrections. A Clippy items-after-tests failure was
corrected by moving the public renderer helper before its test module.

PPM-to-PNG conversion is lossless RGB encoding with no resizing or image edits.
[framebuffer-conversions.json](framebuffer-conversions.json) records source and
converted hashes. Raw PPM files remain in `build/m12c-cpu{1,4}/` and are omitted
from Git to avoid duplicating uncompressed multi-megabyte captures. Raw serial
firmware CRLF bytes are retained; whitespace checks should exclude evidence logs.

## Preservation and final normal image

- [Normal one-CPU result](normal-cpu1/result.json) and [four-CPU result](normal-cpu4/result.json):
  both passed actual init, filesystem C/Rust, IPC/shared sync, two keyboard
  discovery, deferred echo, `hello`, and Shift/Caps/Backspace editing to `AC`.
  Serial, decoded framebuffer text and editing PNGs are preserved alongside them.
- [Serial fallback](serial-fallback/result.json): four-CPU normal boot with
  `-vga none` retained `OS VERSION: Milestone 12c`, kernel/init/service stages
  and completed into the serial textual environment without a fatal error.
- [Process one-CPU](process-cpu1.json) and [four-CPU](process-cpu4.json) focused
  qualification passed (QEMU exit 33). These execute public C/Rust spawn/grant/
  wait calls, controlled completion/termination races, inherited handle rights,
  partial/multipage allocation sweeps and exact rollback/reclamation.
- [Selected init regressions](init-regressions.log), one CPU: `parse_order`,
  `nonzero_bad`, `respawn_zero`, `file_allocation`, `spawn_failure`, `race_publish`
  all passed, including expected fatal outcomes. Per-case configuration, serial
  and result records are under `init/`. Process/late init records may say dirty
  because evidence was being written; executable sources remained at `4dacac6`.
- [Final normal full-system build](build.log) passed after restoring default
  configuration and removing all fixture environment variables.

No full inherited nine-case memory/CPU qualification matrix was run. The curated
selection exercises the modified renderer, process publication fields, supervisor
completion/waiting, errors/pressure and actual console/input path. Physical
ThinkPad startup preservation is unverified and remains the M15 requirement.

The [final restored normal-image result](final-normal/result.json) separately
verifies `Milestone 12c` pixels at actual kernel entry, then init completion and
keyboard editing on four CPUs. Its `kernel-entry.png`, `editing.png` and decoded
console text are preserved. This run used the final normal build after all
fixtures/regressions. Image, kernel and packaged version hashes are recorded.
Every preserved PNG was decompressed and its RGB bytes compared with the source
PPM; all comparisons passed. Runtime-source hashes still match `4dacac6`.
