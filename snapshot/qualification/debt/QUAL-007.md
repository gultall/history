# QUAL-007 — Legacy filesystem error probe uses an assigned open flag

**Open. Assigned to M62.** In the legacy kernel filesystem suite, the native error probe expects fs_open flag 4 with rights 27 to return EOPNOTSUPP. M28a assigned that bit to FS_NOFOLLOW. The kernel rejects the requested write/truncate rights with EINVAL. The assertion therefore prevents the rest of that probe from qualifying the current ABI. The mismatch predates the M31h branch. [Native probe](../../payloads/fs_errors.c#L8) · [Filesystem ABI](../../docs/SYSCALLS.md#filesystem-calls-2736-m9c)

M31h independently exercised its open flags and transfer errors with current native payloads in a production-layout guest. Deferral is acceptable for this milestone. Before using the legacy filesystem error suite as qualification evidence again, select an unassigned bit for its unknown-flag assertion, exercise NOFOLLOW with incompatible rights separately and verify the remainder of the probe on the intended image.
