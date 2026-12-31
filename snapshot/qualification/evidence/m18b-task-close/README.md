# M18b taskbar Close and title control colors

The tested production image SHA-256 is
`e48927cb1ef3175cc378b34850f2ab674df85fb4b4c0da75ba7ff45dce93ae5a`.
`just build` and the packaged version byte comparison passed.

`python3 tools/qualify_m18b.py --no-build` passed on one and four QEMU CPUs.
Guest scanout checks observed a red Close control, blue Minimize and
Maximize or Restore controls, and white glyphs. The pointer pressed a
minimized window's task button with the middle button, released over a
different task to cancel, then successfully middle-clicked the original
task. Its button disappeared when the demo exited and the other window
kept focus. Both boots passed the exact splash glyph check.
[One CPU](desktop-cpu1.json) · [Four CPUs](desktop-cpu4.json)

The four-CPU M18a desktop regression passed on the same image, including
title-bar Close, focus transfer and compositor replacement.
[Regression result](m18a-cpu4.json)

`just fmt`, `just lint` and all 14 window-policy tests passed. The policy
test checked capture ownership, Close ordering, and unchanged focus for
inactive and minimized targets.
