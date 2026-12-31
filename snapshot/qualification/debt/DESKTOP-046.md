# DESKTOP-046 · Profile File Manager thumbnail latency

**Open.**

In the M48a comparison, the median interval from visible filenames to all
cold previews was 796 ms in Gultall under KVM and 187 ms in a running
native Nemo 6.8.7 session. Five runs used four 4K images and three scripts.
These figures predate the JPEG and memory cache changes. They include
scheduling, filesystem and display costs and cannot isolate decoder speed.

Repeat with the current build on a documented corpus and a larger mixed
directory. Measure first listing, first preview and last visible preview
for cold, same-window revisit and new-process disk-cache cases. Record
guest CPU count, host configuration, cache preparation and sample spread.

Instrument queue and worker startup, metadata and source reads (bytes and
calls), fingerprinting, decode and scaling, cache lookup and publication,
UI wakeup, painting and compositor presentation. Account for overlap across
workers and compare with isolated decoder runs and native Nemo under the
same workload. Close with reproducible results identifying the dominant
delays and a recommendation for any further optimization.
