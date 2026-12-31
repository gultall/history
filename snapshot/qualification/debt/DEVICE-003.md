# DEVICE-003 — Intermittent Logitech Bolt pointer slowdown behind a USB hub

**Open. Follow-up requested during M45c qualification.**

The founder intermittently observed a Logitech Bolt mouse becoming
sluggish during sustained File Manager title-bar reversals on the
ThinkPad. The receiver `046d:c548` was at `12.3`, behind the USB 2.0 side
of the Genesys hub. A wired mouse remained responsive in earlier
comparisons. The founder reported that the slowdown did not recur on
the latest build.

Earlier captures showed valid mouse packets and no recorded loss in the
reported samples. The two v1 trace dumps were empty. QEMU exercised
the Bolt report layout, repeated dragging and release, but those checks
cannot measure physical pointer latency. The cause remains open.
See [R45C-05](../../MILESTONE_REVIEW.md#prior-findings-and-qualification-observations)
and the [ThinkPad capture instructions](../../docs/M45c-USB-HUBS.md#thinkpad-hid-packet-capture).

## Closure criteria

- Compare sustained File Manager dragging, pointer motion, release,
  buttons and both wheel directions on the ThinkPad with Bolt and a
  wired mouse, before and after reconnect. Record topology and whether
  secondary storage I/O is active.
- If sluggishness returns, retain the raw native USB HID recording for
  both Bolt interfaces and a healthy comparison with the same setup.
  Correlate continuous physical motion with completion observation,
  drain, seat delivery and frame presentation. Verify any correction
  against the observed failure.

## R45C-09 · Repeat dump timing

The diagnostic kernel recalculates stopped_ns when a frozen capture is
opened again. This inflates the apparent capture duration. Use the first
dump for timing comparisons. Preserve the first stop time per recording
and verify stable headers before using repeated dumps for latency
analysis or closing DEVICE-003. The production kernel excludes capture.
