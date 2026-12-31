# Corrected M15d ThinkPad confirmation

During independent re-review on 2026-11-16, the reviewer asked:

> Have you completed the ThinkPad restoration recheck on the corrected M15d images identified in qualification/evidence/m15d-corrections/hardware-artifact.json? The handoff marks it pending, and M15d requires physical validation before acceptance. If completed, please report the image used and results of the focused checklist in docs/M15d-HARDWARE-TEST.md.

The founder replied:

> completed and worked

This is accepted as founder confirmation of the explicitly requested corrected
ThinkPad restoration recheck. It supplements the original full-checklist founder
confirmation; it is not reviewer-operated physical testing. No per-step results,
photographs or physical-media hash readback were supplied. The response did not
separately enumerate the two images. Its scope is the corrected images and focused
normal/error restoration procedure named in the question, not an unspecified old
build. The reviewer independently verified both local image hashes against that
manifest (provenance.json); this does not verify the flashed physical media.

Normal image SHA-256:
`268bd705ab0541dceb2c7e8b5efc5c5bf9a4105ee915a93f3cd3c2e1b5c950d6`.
Fixture image SHA-256:
`0899922486cd4f9aa8d4edbf5933ecf5d2fda53ea0c8cc6cf381c4e5b329f3e4`.
Runtime correction: `01b6c579324fabd1d94ce4353c6e5fb96aa6d006`.

Historical handoff statements that physical revalidation was pending describe
their submission time. This later confirmation resolves that evidence gate;
independent software review and acceptance remain the reviewer's responsibility.
