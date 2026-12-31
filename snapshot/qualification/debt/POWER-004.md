# POWER-004 · Rapid Power preference changes can lose the first edit

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

With both Power checkboxes initially enabled, disabling battery percentage
and then lid locking in quick succession sometimes saves only the lid
setting. The missing percentage override leaves the default enabled.
The M44d review observed this twice in three installed KVM runs and once
in three M44c control runs. A run with 600 ms between clicks passed.
Normal edits and persistence succeeded on both releases. The same failure
predates direct-map removal, so this does not gate M44d.

Investigate the single pending action in [Power](../../payloads/power_settings.rs)
and event dispatch during [client](../../payloads/desktop_client.rs) reply
waits. Multiple activations can overwrite the pending action before the
main loop consumes it. The failing runs establish the symptom, without
tracing the precise event ordering.

For closure, verify both orders of rapid distinct checkbox edits, repeated
toggles of one checkbox, and persistence after sign-out and reboot. Confirm
the saved values and live controls agree without requiring pauses between
edits. Preserve per-user isolation.
