# Post-fix M42b measurement evidence

[Raw trials](raw-trials.tar.gz) contain the source and image identifiers, QEMU
commands and device settings, timing records, guest logs and benchmark data.
The archive includes visual endpoint captures as lossless PNGs.
[Derived statistics](derived.json.gz) are generated with `just profile-m42b-report`.
[SHA-256 checksums](SHA256SUMS) cover both archives.

Build the normal, trace and kernel images at source
`a0f5cc49dae6f7440d0b33a864e1d347f19ef2d1` with `SOURCE_DATE_EPOCH=1797249600`.
Use the enrolled fixture and commands in the
[original report](../../../../docs/M42b-PERFORMANCE.md#reproduction).
The repeated series used five normal boots, three zero-countdown boots,
three trace boots, five normal and three traced launches per application,
three memory runs, three I/O runs, and three kernel allocator boots.
The storage runs used separate output directories (`io-1` through `io-3`).

The raw boot control uses the existing sign-in endpoint and makes new raw
copies of the assembled disk for each boot. Keep the firmware, source images,
enrollment and one-second countdown fixed for both runs. QMP records the
effective device flush setting and the block counters before VM exit. A third
cohort uses the persisted data partition from the first writeback trial as
its enrollment source. Its first boot completed administrator provisioning
and allocated the owner audit reserve. Each repetition starts a new guest
from a copy of that provisioned disk state.

```sh
export PYTHONPATH=tools
source_commit=a0f5cc49dae6f7440d0b33a864e1d347f19ef2d1
enrolled=build/m40a-final-boot-candidate/boot.img
control=qualification/evidence/m42b/reassessment/raw-boot-control.py
python3 "$control" writeback build/m42b-normal.img "$enrolled" build/m42-raw-flush --commit "$source_commit" --mode boot --runs 3
python3 "$control" unsafe build/m42b-normal.img "$enrolled" build/m42-raw-no-flush --commit "$source_commit" --mode boot --runs 3
python3 "$control" writeback build/m42b-normal.img build/m42-raw-flush/boot-01/private-raw.img build/m42-raw-provisioned --commit "$source_commit" --mode boot --runs 3
```

Extract the raw archive into a fresh directory and pass its cohort directories
to `just profile-m42b-report` to recalculate the serialized statistics.
[Reassessment and priorities](../../../../docs/M42b-REASSESSMENT.md).
