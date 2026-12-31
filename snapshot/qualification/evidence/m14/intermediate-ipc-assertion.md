# Intermediate WC-build assertion

One four-CPU process regression run on the initial indexed/WC work-in-progress
image exited35. Tool-observed artifact hashes: image
`8eb06bec5f6ca016474eb21aa3c20b22040dc07b83b78f15a38e95d9c7746f2d`, kernel
`14c01fa7e6143dea1c48e237ffa70878423f9d516d343c421f657c50df721174`.
The final raw log was overwritten by the subsequent rerun before archival; this
is an observation record from inspected tool output, not a reconstructed raw log.

The tail reached C/Rust process ABI passes and then panicked with a userspace
test assertion id386, RIP0x402451, detail14. Resolving RIP against the current
qualification ELF identified environment_probe.c's IPC message helper. The return
value was not logged, so no IPC errno or causal diagnosis is claimed.

The final WC implementation includes the independently necessary per-output-lock
SFENCE before unlock. A failure-only r/h/send diagnostic was also added to the
unchanged environment probe assertion. Two subsequent runs on the same fenced
image passed the full process/environment suite; see indexed-process-pass1/2.
Image hash for those two runs is
`641f4345f67230facca385df58a38fd2aed076c9e04a6f470b8b33163de50ac5`.
Do not claim the fence conclusively explains the earlier IPC assertion. This
non-reproduced observation is disclosed for independent review; the assertion
and all required markers remain intact.
