# M18b title-bar double-click verification

The production image SHA-256 is
`5b41ed5d9efcf8d65538dd1c43536cf7b3059ab9990e78306fee833455addf85`.
`cmp config/version.jsonc build/version.jsonc` passed.

`python3 tools/qualify_m18b.py --no-build` passed on one and four QEMU CPUs.
QEMU pointer input double-clicked the moved and resized Teal
window's title bar. Scanout checks observed the full client redraw at
maximized size and the exact previous normal geometry after a second title
double-click. The test also exercised the title control independently.
[One CPU](desktop-cpu1.json) · [Four CPUs](desktop-cpu4.json)

`python3 tools/qualify_m18a.py --no-build --cpus 4 --label 'Milestone 18b'
--output build/m18b/title-click-regression` passed on the same image.
[Regression result](m18a-cpu4.json)

`just fmt`, `just lint`, `just test-window-policy` and `just build` passed.
The policy tests covered time and position limits, pointer jitter,
dragging through the original press location, seat reset and restoration.
