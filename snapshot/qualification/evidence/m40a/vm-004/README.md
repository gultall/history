# VM-004 qualification

The tested runtime is `6d4a18bd851a4d3f471fddfe3b323ecf2c832d6a`.
[Image digests](images.sha256) distinguish the production and instrumented
images. The desktop polish image previously supplied for testing was kept
at its original path.

The [instrumented installed KVM run](instrumented-result.txt) exercised the
M39d qualifier with ext4 and `--cancel-page-in`. The fixture terminated
thread 73 after an executable page was read and before the VM lock was
reacquired. The [serial excerpt](serial-excerpt.log) records retirement of
that exact address space and the genuine protection, demand-allocation, and
executable I/O failures from the same run. The runner checked for absence of
a `USER_FAULT` entry and a crash record for the cancelled instruction fetch.
The [guest summary](sys-summary.json) reports release 0.40.1.

The report from the [M39e data-mapping and Toybox parity check](m39e-production.txt)
uses the production image. The historical driver ran with its expected
splash label and kernel release adjusted to M40a. The production
[Terminal check](terminal-closes.txt) opened and closed 12 Terminal windows
with Alt+F4 in a separate installed KVM guest.

Boot qualification completed all five KVM runs per image against the accepted
M39g reference. Median time to sign-in was 9,420.99 ms for the reference and
9,398.90 ms for the candidate, within the threshold.
[Summary](boot-summary.json) · [Per-run timings and serial output](boot-runs.tar.gz)

Review of [VM-004](../../../debt/VM-004.md) remains part of M40a acceptance.
