# QUAL-009 — Concurrent action output can break the precedence assertion

**Open. Assigned to M62.** Correct the observation before using the M32b precedence driver's serial line counts as sole evidence in a later qualification.

During independent M32b qualification on four KVM vCPUs, a successfully launched script printed between the runner's diagnostic prefix and the failed filename. The serial capture contained both action results, but the driver counted only 95 of 96 expected contiguous prefixes. The complete log accounted for both sessions, and the same candidate passed on a second run. Independent session and override checks also passed.

The runner's formatter sends fragments to the shared console. Independent actions may write there between fragments. Preserve action independence. A correction can collect each diagnostic in the runner and submit a complete record, or qualify each selected action through a durable, independently identifiable guest result. Verify repeated sessions with concurrently printing actions and confirm that an actual missing launch still fails qualification. Deferral is acceptable because the first capture accounts for every selection and a second execution passed.

[Runner diagnostics](../../payloads/login_actions.rs) · [Precedence assertions](../../tools/qualify_m32b.py)
