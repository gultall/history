# M15e ThinkPad validation: founder approval with OOM exception

Date recorded: 2026-11-17. Target: designated ThinkPad, reported as having 32 GB
RAM. Status: **founder-reviewed and approved physical qualification, except the
OOM test blocked by VM-002**. Independent milestone acceptance remains pending.

After receiving the physical checklist and discussing the prolonged OOM probe,
the founder explicitly directed:

> Consider M15e reviewed and approved on thinkpad hardware, minus the OOM test which is blocked by VM-002

This confirms the supplied ThinkPad procedure's physical review/approval with
one explicit exception: `/tests/console_probe oom` is **blocked, not passed**.
The founder approved deferring the VM scalability remedy and made
[VM-002](../../../debt/VM-002.md) blocking M21 acceptance. This physical OOM
exception is authorized by the founder; it is not an implementation-agent waiver.
Existing passing QEMU OOM evidence remains separate and unchanged.

The procedure is [M15e-HARDWARE-TEST.md](../../../../docs/M15e-HARDWARE-TEST.md).
Its prescribed artifacts were built from code checkpoint
`7844eaace2af6137bb734ad04ae8d510ac7fde09`:

| Prepared image | SHA-256 |
| --- | --- |
| `build/m15e/thinkpad.img` | `6d2acdfd32e208a613c732d6d268e5534b54d4f1bbc11f0d5d08e03ac39ba757` |
| `build/m15e/thinkpad-fixtures.img` | `2378a9c5012f518a62365c86ca584894ddfc25a4600690ece01cd367d7c7617a` |

These identify the supplied images, not an independently reported hardware hash
readback. No per-step transcript, photographs, firmware/display measurements,
timings or completed physical OOM result were supplied. None is inferred. This
is founder-reported physical evidence, distinct from agent-observed QEMU runs.
No agent hardware execution or new automated test was performed to record it.

Capture-time artifact/environment/result JSON retains its original `unverified`
hardware fields. This later approval updates the current qualification status
without rewriting those historical observations or claiming the OOM test passed.

Independent milestone validation, acceptance, integration, annotated tagging and
verified remote publication remain governed by `git_for_ponderosa.md`. This report
does not authorize implementation-agent publication or the next milestone.
