# M42b QEMU measurements

[Raw trials](raw-trials.tar.gz) contains source and image identifiers, QEMU
arguments, host and guest timestamps, serial logs, per-operation guest
outputs and error records. The framebuffer witnesses are lossless PNG
encodings of the captured PPM files. The included early failed attempts
are separate from the final measurement cohorts.

[Derived statistics](derived.json.gz) contains the phase, launch, I/O and
allocation calculations from the final cohorts. Use the reproduction
commands in the [performance report](../../../docs/M42b-PERFORMANCE.md) to
build images and repeat all workloads. To recalculate from this archive,
extract it into an empty directory and pass the primary `m42b-e-*`
directories and `m42b-heap-runs` to `just profile-m42b-report` from the
repository root. The raw manifest identifies the different source commits
used for the normal, trace, workload and comparison images.

[Installed splash](version.png) ·
[Installed fetch and kernel summary](version-observed.txt) ·
[Artifact checksums](SHA256SUMS)
