# M19b independent review corrections

The isolated build passed just fmt, just lint, just build, and all 17
window-policy tests. The three terminal grid tests failed against the
original efa1c17 grid and passed against the correction. They cover the
reported carriage-return and narrow/widen sequence, a longer soft-wrap
chain, and cursor placement at a wrap boundary.
[Terminal grid test](../../../../tools/terminal_grid_test.rs)

The corrected QEMU two-session demo passed on one and four CPUs and
verified the Milestone 19b splash. The hosted-console probe filled the
FIFO, observed a blocked writer, rejected an invalid drain without freeing
a slot, then drained and observed writer completion in order. Closing a
second host with a full FIFO retired its writer. The existing screen
assertions covered line editing through resize, scrolling, window closure,
and survival of the other shell.
[Native probe](../../../../payloads/terminal_probe.c) · [One CPU](terminal-cpu1.json) · [Four CPUs](terminal-cpu4.json)

Hardware integration remains scheduled for M20.
