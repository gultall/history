# M15a ThinkPad validation: founder confirmation

Date recorded: 2026-11-16. Target: designated ThinkPad P16 Gen 2.
Status: **physical validation confirmed by the founder; independent milestone
review and acceptance remain pending**.

After receiving the M15a ThinkPad review instructions, the founder reported:

> I can confirm validation on the ThinkPad

This confirmation applies to the supplied review checklist: boot/version/startup
and prompt; ANSI palette, Regular/Bold ASCII readability and clipping, controls,
split/malformed input, scrolling and cursor visibility; incomplete-sequence
recovery and shell editing; filesystem/environment/PATH/error/clock and respawn
regressions; unchanged echo and intentional startup-failure images.

The instructions identified these already QEMU-qualified prepared candidates:

| Image | SHA-256 |
| --- | --- |
| `build/m15a-hardware/shell.img` | `c3527f81763b614ef9cc5e4c9c966ed5429715bd878d1fe03151b0980e34a1d6` |
| `build/m15a-hardware/echo.img` | `e2c4b7cd929e505959893a308b7eadaafdb8da73dbb63f6cb75f284292c44786` |
| `build/m15a-hardware/failure.img` | `34dca37b010cd3670ce5e8e0a568cd3d7b3c48a90b06314bdb122bb95cc016ac` |

These hashes identify the prescribed artifacts; the founder supplied no separate
hash readback, photographs, video, per-step measurements or firmware changes in
this confirmation. No exact physical display mode, clock interval or timing is
inferred. This is founder-reported physical execution, distinct from the retained
agent-observed QEMU results. No new agent hardware execution or automated tests
were performed to record this report.

The original generated manifests and QEMU results retain their capture-time
`pending`/`unverified` or `hardware_verified: false` fields. They are historical
records of artifact preparation and emulated execution; this report supplies the
subsequent physical-validation status without rewriting those observations.

The confirmation does not authorize implementation-agent integration, tagging or
publication. Follow `git_for_ponderosa.md` for independent acceptance and publication.
