# QUAL-003 — M9c filesystem race fixture checkpoint identity

**Independently resolved on the M23 candidate.** The native fixture changes from checkpoint 13 (read pinned before close) to checkpoint 14 (cwd snapshot before chdir). The wait in hook 7 reads REACHED before checking STAGE. It can read true from the previous checkpoint, then observe the newly armed stage before its worker reaches that checkpoint. The parent can then change cwd too soon. The waiter needs to observe arrival for the requested stage and invocation together. [Kernel barrier](../../kernel/src/filesystem_tests.rs#L61) · [Native caller](../../payloads/fs_races.c#L27)

One implementation four-CPU run asserted in the fixture. Its generic assertion does not identify the failed condition, so attribution to this race is unconfirmed. The implementation repeat and four fresh independent SMP boots passed. M17's file and directory publication checks have separate, task-specific synchronization and independent observers. [Archived failure](../evidence/m17-r17-03/filesystem/fs-smp-first/result.json)

Before using this fixture as evidence for pinned close or concurrent cwd snapshot in another acceptance review, make arrival identify the current invocation, give the caller assertions distinguishable diagnostics, and verify both interleavings on SMP. Investigate any remaining failure after repairing the fixture.

## Independent M23 disposition

The checkpoint tracks arrival, stage, target and invocation generation under a single lock. Distinct native assertion sites identify failures. Independent one- and four-CPU runs at the M23 review checkpoint passed pinned close, cwd snapshot and shared cwd, followed by exact cleanup.
