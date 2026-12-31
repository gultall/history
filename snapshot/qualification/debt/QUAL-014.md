# QUAL-014 — Folder-action recorder option dispatch

**Resolved in the combined debt qualification, 2026-12-05.** The installed
QEMU guest recorded each literal `-`, `-a`, `-b`, `-p`, `-m`, and `-r` as a
single NUL-terminated argument. The separate probe passed direct directory,
background-stream, and absent-stream checks.
[Fixture source](../../payloads/qualification/folder_action_probe.c).

When invoked with one literal argument consisting of a single hyphen, the stream-probe dispatch reads the third byte before checking the second. The argument supplies only the hyphen and its NUL terminator. The value beyond the terminator depends on the startup memory layout. The same dispatch also consumes literal `-a` and `-b` as probe controls. This limits the fixture's use as a general argv recorder.

Deferral is acceptable for M39g. The recorder is built by the host driver for disposable guest fixtures. The installed folder-action clients do not contain this dispatch. The milestone's required literal, empty and oversized comparisons and the explicit stream probes use distinguishable inputs.

Resolve before using this recorder to qualify arbitrary single-argument values or extending its mode dispatch. Give probe control an unambiguous invocation separate from recorded arguments and cover the single hyphen and literal mode-like strings.
