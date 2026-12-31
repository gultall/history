# M38a corrective implementation and evidence

`milestone_38a_dev` begins at accepted M37a
`d159b9d16f5aad83376a1bb18be12ee6d220e5fb`. The reviewer exercised
`ecf6a26472a1601a264f45eb2bb6addaa8702bed` and recorded findings in
`806c42d4`. The corrective source checkpoint is `9990febf`.
The original handoff, independent review, and evidence remain in history.

| Commit | Correction |
| --- | --- |
| `3fe9b84e` | Bind process observation links to shared ownership at runnable publication. |
| `67508d57` | Register the mapped xAPIC page and capture virtio MSI-X mask writes. |
| `9990febf` | Add the sysfs storage identity, bound CPU sampling, recheck report authority at copyout, and add focused qualification. |

## Finding resolutions

**R38A-01.** Registry preparation saved a pointer derived from a shared
borrow that construction later followed with exclusive process writes.
`process_observation.rs` and `task.rs` now fund a detached link keyed by
PID. Before either runnable publication path releases the destination
queue, it installs a shared reference to the fully initialized process.
Aborted construction destroys a detached node. At last executable exit,
the retiring task pins the process while the registry unlinks and drops
the node. Scalar reads borrow the linked owner only under the index lock.
Termination clones the shared owner under that lock, then enters
cancellation after releasing it. Normal and bootstrap publication,
delegated launch, denial, stale PID and retirement were exercised through
the installed GUI, native probes and SMP VM and thread regression.
The pointer-lifetime correction is established by the ownership changes
and source inspection.

**R38A-02.** Call 50 encoded the distinct reports backend with the devfs
discriminant. `filesystem.rs`, `df`, the C and Rust SDKs, and the syscall
reference now use sysfs value 6. Prior values 1–5 retain their meanings.
The native probe checks inode and mount reporting for both filesystems.
The `df` assertion rejected the reviewed image's devfs classification and
passed with the corrected images. Calls 27 and 29 now document sequential
reads, failed copy retry, opening-subject binding and retained-handle
authorization. The report reader rechecks the subject after acquiring
the VM guard. Native tests cover bad copyout and retry, nonzero offset,
and denial of a hardware-map open from an ordinary account.
[Reviewed output](reviewed-mount-types.txt) · [Corrected output](mount-types.txt)

**R38A-03.** The local APIC mapping bypassed device registration. The
permanent mapping now registers `[0xfee00000, 0xfee01000)` using the
architecture's validated base. Virtio GPU, input and block owners publish
configured MSI-X routes masked and use one transition path for unmasking,
temporary IRQ service masking and reset. The route lock orders the vector
control write and metadata copy, and the report copies records without
reading hardware. The old data had neither the APIC entry nor a single
known mask among five MSI-X routes. Corrected KVM maps recorded the APIC
page and five Boolean states. M22 Silent and Quarantine verified that the
retired block routes report masked with both acknowledged and unacknowledged
reset. The maps remain a partial inventory of known resources.
[Hardware maps](hardware-maps.jsons) · [Negative comparison](negative-platform.txt) · [Retirement log](block-reset-serial.txt)

**R38A-04.** The CPU writer and readers previously took the same IRQ-off
spinlock. The local timer now advances exactly one of two atomic counters
for busy and idle ticks. A reader accepts the idle observation only when
its two bracketing busy observations agree. After three attempts or on
counter exhaustion, both values become null for that CPU and for the
aggregate. The timer path never acquires a reader lock. Host tests verify
ordinary accounting, retry, exhaustion, and exactly three interrupted
attempts. The native probe captured all four logical CPUs under idle,
single-worker, and four-worker load.
[Host tests](cpu-tests.log) · [Per-CPU results](cpu-measurements.txt)

**R38A-05.** The opt-in kernel parked a native caller after staging report
bytes and before VM acquisition and copyout. A same-account caller ended
that PID through call 57. The blocked read resumed, recorded zero delivered
bytes and followed the ECANCELED path. A subsequent process report omitted
the retired PID. The hook is limited to the test image. The first validator
attempt split a multiline core report into lines. The rerun parsed complete
JSON objects and passed the ABI, CPU measurement and cancellation checks.
The designated ThinkPad measurements remain pending.
[Cancellation transcript](report-cancellation-serial.txt) · [Fresh report](after-cancel.json) · [Physical steps](../../../docs/M38a-THINKPAD-QUALIFICATION.md)

## Verification and evidence scope

Fedora 45 x86-64 host, QEMU 11.1.3 and rustc 1.99.0. The sandbox's KVM
device check failed and the escalated read/write check passed. All guest
demonstrations recorded here used KVM.

- Production, ThinkPad collector, and cancellation fixture images built
  with `tools/ponderosa.py build --system --system-image IMAGE`. Set
  `PONDEROSA_M38A_TESTS=1` for the collector and set both that variable and
  `PONDEROSA_M38A_REPORT_TESTS=1` for the cancellation fixture.
  The ThinkPad and production kernels, fetch, Resource Monitor and df
  match byte for byte. The ThinkPad probe predates the test-only `end`
  subcommand, which is present in the cancellation fixture. Image hashes
  and extracted executable hashes identify the copies actually used.
  [Fingerprints](artifact-sha256.txt) · [Source hashes](source-sha256.txt)
- `just fmt`, `just lint`, `just test-cpu-samples` (3),
  `cargo test -p ponderosa-core --lib` (90),
  `just test-terminal-grid` (12), and `git diff --check` passed.
  Production and the combined report-test and block-test kernel Clippy
  configuration passed.
- `tools/qualify_m38a.py` in its full installed mode and with
  `--fetch-only`, `--launcher-only`, `--delegation-only`,
  `--hardware-json` and `--corrective` passed on the required variants.
  The production image showed the Milestone 38a splash and kernel
  `0.38.1`. Same-image fetch on 4 CPUs / 1024 MiB and 2 CPUs / 640 MiB
  reported 1,037,598,720 and 635,011,072 managed bytes and advancing uptime.
  The integrated run covered process CPU and resident memory changes,
  concurrent disk read and write activity, Programs and search, End Process
  cancel and confirm, stale PID, protected init, denial across effective
  accounts, resize and continued Terminal use.
  [Splash](version.png) · [Disk capture](active-disk-read-write.png) · [Installed results](integrated.log)
- `tools/qualify_m21_vm.py --cpus 4 --ram 512` passed the focused demand,
  VM and thread checks. `tools/qualify_m22_faults.py Silent Quarantine`
  passed with the mask assertion enabled.
  [VM and thread results](vm-regression.log) · [Block retirement](block-retirement.log)
- Repeated the review's native semaphore handoff and residency workload
  on local M37a and corrected M38a installed boots with 4 CPUs and 1024 MiB.
  Three trials of 5,000 handoffs yielded medians of 157.04 ms and 160.13 ms
  (+2.0%). This comparison includes normal guest and scheduler variation.
  The corrected candidate also preserved the residency baseline on reservation,
  untouched demand allocation and a rejected overlap. A touched page added
  4 KiB, eager and shared mappings added 128 KiB, and release restored the
  baseline. One and four workers increased thread counts to two and five
  and produced approximately 395 and 1,584 process ticks over four seconds.
  [M37a measurements](accounting-base.txt) · [Corrected measurements](accounting-candidate.txt)
- Disposable NVMe and virtio-blk partition probes measured two successful
  reads totaling 2,048 bytes, each counted once in sysfs and QEMU, with
  stable idle counters. On injection, each device recorded one failed
  read in QEMU and no changes to the guest's successful I/O counters.
  [NVMe](partition-nvme.log) · [Virtio-blk](partition-virtio.log)
- The current ThinkPad collection commands completed with the exact flash
  image in a live KVM guest. The first rehearsal exposed unsupported
  stdout append syntax. The updated instructions write separate files and
  combine them with `cat`. The successful bundle includes all six CPU
  snapshots, boot memory and reclaim lines, and the Administrator maps.
  [Live QEMU results](live-collection.log) · [Live QEMU bundle](live-qemu-collection.txt)

The corrected kernel, report bytes and df invalidate the earlier runtime
fingerprints and affected report, launch, storage and sampling observations
as evidence for this checkpoint. The old results remain useful for the
review's negative comparisons. The production fetch and Resource Monitor
ELF hashes still match the reviewed artifacts. The previous splash label
and hardware-success statement remain historical observations.

Existing M45a and M53 debt entries FS-011 and POWER-001 were present as
uncommitted work at intake and remain outside the corrective commits.
PAYLOAD-001's continuing ABI obligation applies and is covered by the
reference and SDK changes. No additional debt disposition was made.
