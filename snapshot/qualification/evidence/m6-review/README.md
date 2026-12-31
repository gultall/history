# Independent M6 evidence

See the root MILESTONE_REVIEW.md for commands, scope, results and interpretation.
The reviewer rebuilt and ran the unchanged submitted executable sources.
review-state.json pins those sources and the founder's M6-only QEMU exception.

qualification.log and cpu{1,4}-ram128.{json,log,stderr} record just qualify-m6.
qualification-manifest.json is the recipe's last (4-CPU) aggregate manifest.
normal1/normal4 contain the production demos; early1 is a separate earlier capture.
Normal build/demo commands are in the corresponding logs and manifest JSON.
PNG conversion records preserve original PPM hashes and decoded RGB equality.

Retained negative pixel checks are intentional evidence: normal1's late boot-row
comparison sees circular-console wrap; early1/pixels-vm.json sees B/C interleaving
in the VM row. early1/pixels.json and normal4/pixels.json pass stable boot rows.
These are not reported as successful strict VM comparisons.

SHA256SUMS covers all files here except itself. No physical test was performed.
