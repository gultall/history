# BITBLAST-003 — Installer reads and hashes the release media twice

**Open. Assigned to [M61a](../../milestones/61/61a.md).**

## Reproduction

1. Boot Gultall installation media and launch Bitblast. Observe **Checking
   installer media** before reaching the setup screens.
2. Choose a valid installation target and confirm **Install Gultall**.
   Observe **Verify installer media** before target writes begin.

**Reported result.** Bitblast performs two full source checks with unchanged
installation media, adding a wait at launch and another after confirmation.

**Expected result.** Avoid reading and hashing every source artifact twice for
the same installation. Keep accurate partition sizing at review and verify the
actual bytes used for installation before any target writes.

## Initial diagnosis

At launch, Bitblast reads the manifest and copies and hashes all three release
artifacts. It uses those copies to calculate required partition capacity, then
discards them. On confirmation, the worker checks the manifest again and
reopens, copies, and hashes the same artifacts. The worker installs from the
second private copy. Both calls use the same snapshot routine.
[Startup check](../../payloads/bitblast.rs#L1099) ·
[Confirmation check](../../payloads/bitblast.rs#L715) ·
[Snapshot routine](../../payloads/bitblast/source.rs#L173)

M30a explicitly calls for both passes under the current design. Evaluate which
work can be shared or removed before changing it. Preserve the review sizing
checks and the guarantee that a changed or unreadable release fails before
target reservation. Verify the result by measuring source reads on unchanged
media and checking that a corrupted or changed release leaves a disposable
target byte for byte intact. Keep target readback verification.
[Accepted M30a design](../../docs/M30a-PREIMPLEMENTATION.md#storage-and-boot-design)

The duplicate work was confirmed in source. The GUI sequence and its timing
come from the report and have not been independently measured.
