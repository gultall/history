# M15d ThinkPad validation: founder confirmation

Date recorded: 2026-11-16. Target: designated ThinkPad P16 Gen 2.
Status: **physical validation confirmed by the founder; independent milestone
review and acceptance remain pending**.

After receiving the M15d ThinkPad validation instructions, the founder reported:

> verified on ThinkPad

This is recorded as confirmation of the supplied physical validation procedure:
normal-image boot/version/startup, native rich manuals, page/row navigation and
boundaries, q and restored prompt/cursor, plain output, shell editing/history,
child-time typeahead discard, environment/clock and Caps/Num consistency, followed
by the fixture-image input/allocation/output failure and restoration-status checks.
The persistent procedure is [the hardware checklist](../../../../docs/M15d-HARDWARE-TEST.md).

The supplied instructions identified these prepared artifacts:

| Image | SHA-256 |
| --- | --- |
| `build/m15d/thinkpad.img` | `0ebdbd07790f4f93173c73f4d44e4bd132b12999943f8c55f11e17fca65c69b2` |
| `build/m15d/thinkpad-fixtures.img` | `3b5feb755baea383ac49918eb8775c5ddc8a80d8d666964330e90da6ab8a0b90` |

Runtime implementation: `a4083d8c981dfc53d8b920af7d8ef3043785f144`.
The artifacts and their preparation hashes are documented in
[hardware-artifact.json](../hardware-artifact.json). These hashes identify the
prescribed images; the founder supplied no separate hash readback, photographs,
serial capture, per-step results, display geometry, timings or firmware changes.
No such measurements are inferred from this brief confirmation. This is
founder-reported physical execution, distinct from agent-observed QEMU evidence.
No new automated tests or agent hardware execution were performed to record it.

Original artifact manifests and QEMU results retain their capture-time
`unverified` / `hardware_verified: false` fields. This subsequent confirmation
updates the physical-validation status without rewriting those observations.
The evidence index/checksum manifest includes this new report.

This confirmation does not constitute independent milestone acceptance or
authorize implementation-agent integration, tagging, publication or M15e work.
Follow `git_for_ponderosa.md` for independent review and publication.
