# ACPI-001 · Replace the shutdown-only AML executor

**Resolved during independent M44 review of b8f314b5.**

The runtime worker and committed S5 path share one interpreter owner.
The reviewer verified telemetry, event dispatch and USB S5 under KVM.
The founder confirmed P16 battery and AC operation, trackpad input,
USB persistence and physical power-off. See the [review](../../MILESTONE_REVIEW.md)
and [runtime contract](../../docs/M44-IMPLEMENTATION.md).

M27 introduces a one-shot ACPICA execution path for ThinkPad S5. Before M44
acceptance, replace it with a general runtime ACPI service and route orderly
shutdown through that service. Keep firmware execution kernel-owned and
preserve the existing shutdown authority, flush, and failure contracts.

The replacement must define interpreter ownership and concurrency, checked
operation-region mapping, resource and timeout handling, EC serialization
and firmware arbitration, and SCI/event delivery for battery and AC.
Verify the existing ThinkPad trackpad and USB shutdown/persistence paths
alongside the new battery and AC behavior.

[M44 gate](../../milestones/44/44.md)
