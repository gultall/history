# M18a corrective qualification

The production and regression guests tested source
`97647d06b42c75e2df4dc2fe041410c42b50162f`. The
[manifest](results.json) records the source tree, image and artifact hashes,
and each guest result. The archived VGA captures were checked against the
exact `Milestone 18a` glyphs. The graphical captures show the surviving
window after Close and after Q immediately followed by the Menu chord.

Run `just test-window-policy` for the eight policy tests. The
[negative run](checks/policy-before.log) used the three new order tests
against the policy from the independent review checkpoint `41479c6`,
whose compositor source matches the reviewed submission `48e98bc`.
Those tests exposed lost click and key events, skipped focus boundaries,
and Close preceding keys. Both [independent Rust probes](../m18a-review/input_order.rs)
also ran on the corrected implementation in a temporary source copy.

Run `just build`, then `python3 tools/qualify_m18a.py --no-build` for both
production guests. The archived run used the same entry points with the
output root set to `build/m18a-corrected` to keep the earlier run intact.
The initial sandboxed QMP bind failed. Both completed runs used local
QMP socket access.

Replay the selected M17 regressions with
`python3 tools/qualify_m17.py --case text --case authority --case transactions --case refresh`.
The archived run used the production image for text, then built each of the
three fixture profiles and booted one- and four-CPU guests for each case.
Their output root was `build/m18a-m17-regressions`. Restore the production
image with `just build` after running fixture profiles.
