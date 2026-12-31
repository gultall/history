# BOOT-006 — Boot from a USB drive through an external hub

**Closed in [M45c](../../milestones/45/45c.md).** The ThinkPad selected
the SuperSpeed Patriot BOT disk at 20.2 through Genesys after rejecting
the unrelated SanDisk. Root and data mounted as intended. The founder
confirmed firmware selection, persistence after orderly shutdown and
power-on, and direct boot. Duplicate and absent media checks passed
under KVM. The founder waived repeating these two cases on physical
media. See the [independent review](../../MILESTONE_REVIEW.md).

[M27](../../milestones/27/27.md) qualifies the direct USB boot path on
the ThinkPad. [M45c](../../milestones/45/45c.md) adds downstream discovery
for the running system. When the configured boot drive is behind a hub,
native discovery before mounting the root must traverse the hub path
and find the drive by its configured GPT disk and partition identities.

## Closure criteria

- On the ThinkPad, cold boot from a supported USB system drive through
  an external hub and verify that the native kernel mounts the intended
  root and data volumes. Record the firmware boot entry, port topology,
  negotiated speed and storage transport.
- Exercise file I/O, an orderly shutdown and a fresh boot. Verify the
  data write and repeat a direct-port boot as a regression check.
- Exercise candidate discovery with an unrelated drive present and
  verify that the configured identity determines selection. Preserve
  the existing refusal of ambiguous media. Confirm bounded boot failure
  when the configured system drive is absent.

Boot evidence must reach the running OS with the hub still in the path.
