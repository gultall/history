# M42b performance reassessment

This rerun measures source `a0f5cc49dae6f7440d0b33a864e1d347f19ef2d1`
after routine demand-fault logging was removed, firmware console replay moved
past the first virtio frame, and Limine adopted a one-second countdown.
The [original baseline](M42b-PERFORMANCE.md) records the pre-change workloads
and the controlled replay comparison. [Raw trials, derived statistics and
reproduction commands](../qualification/evidence/m42b/reassessment/README.md).

The installed runs used the original enrolled disk and QEMU 11.1.3 with
KVM, four vCPUs, 1 GiB of RAM, virtio graphics at 800×600, and a file-backed
virtio-blk disk on the Ryzen AI 9 HX PRO 370 host. Each launch trial started
from a fresh guest disk, then closed and relaunched the same application.
Host file caches remained warm. The I/O workload used writeback caching
with device flushes enabled. The profile build added timing checkpoints and
workload payloads. User-visible timings come from the normal build.

## Boot and storage durability

With host flushes enabled, graphical sign-in took **3.75 s** once the fixture
had completed provisioning, versus **5.72 s** whenever a trial reset the
disk to the older enrolled state. The first boot reported administrator
provisioning and created the 64 KiB owner audit reserve. Trials seeded from
the data partition after one completed first boot issued **74 flushes** and
**126 writes**, down from **451 flushes** and **839 writes**. The median from
init service scanning to greeter launch fell from **2.18 s** to **0.18 s**.
The control retains all persisted changes from the first boot, so its result
establishes the combined state-dependent cost. Attribution to individual
files and callers requires an I/O trace.

On the older enrolled data, acknowledging flushes without forwarding them
to the host cut the raw-disk median to **3.86 s**. Both raw-disk modes issued
exactly **2,629 reads, 839 writes and 451 flushes** per boot on that data.
QEMU spent a median **1.77 s** servicing those flushes with forwarding enabled
and **0.14 s** after provisioning. Greeter launch to sign-in took about
**0.25 s** across all three raw-disk cohorts. Flush suppression was used only
on the disposable control.

The original boot recipe uses QEMU snapshots. QMP reported `no-flush=true`
for that mode. On this like-for-like snapshot comparison, the median fell
from **9.35 s** to **3.82 s**. The new zero-countdown snapshot control reached
sign-in in **2.89 s**. The normal snapshot cohorts differed by **0.94 s** at
their medians. The firmware-handoff-to-kernel interval fell from **1.17 s**
to **0.16 s**, which localizes that difference to the loader.

| Installed boot | Sign-in observations (s) | Median (s) |
| --- | --- | ---: |
| Raw disk, provisioned data, host flushes enabled | 3.775, 3.751, 3.734 | 3.751 |
| Raw disk, older data, host flushes enabled | 5.717, 5.728, 5.659 | 5.717 |
| Raw disk, older data, host flushes suppressed | 3.950, 3.863, 3.863 | 3.863 |
| Normal snapshot, one-second countdown | 4.352, 3.787, 3.856, 3.821, 3.824 | 3.824 |
| Normal snapshot, zero-countdown control | 3.138, 2.887, 2.827 | 2.887 |
| Profiled snapshot, one-second countdown | 4.232, 4.016, 4.029 | 4.029 |

The slowest normal boot spent **597 ms** in the early marker interval from
kernel entry through the start of ACPI validation. The other four took
**83–92 ms** there. Greeter start through sign-in stayed at **245–250 ms**
across all five runs. After the loader, the largest repeatable idle interval
is the **1.02 s** from the splash input marker to init publication. In the
traced snapshot boots, the kernel park itself took **1.003 s**. Volume mount
and init executable preparation took **27.5 ms** and **7.0 ms** respectively.
The ten normal launch trials also booted with host flushes enabled. Their
median sign-in fell from **11.23 s** in the original cohort to **5.73 s**
in the rerun, which ranged from **5.65 to 5.89 s**.

In the six launch traces, firmware replay began a median **3 ms** after the
greeter input-ready event and finished **1.73 s** after it. The greeter
worker began loading its font in about **4 ms** and spent **161 ms** on the
font. Phase intervals are calculated per trial before taking the median.

## Applications

Five normal first launches and five relaunches per application supplied a
visible foreground frame and a visible response to a key.

| Application | Launch | First frame median (range), ms | Menu click to visible key response, median ms | Key request to visible response, median ms |
| --- | --- | ---: | ---: | ---: |
| Editor | First | 650 (612–656) | 680 | 30 |
| Editor | Relaunch | 647 (607–703) | 680 | 31 |
| Calculator | First | 291 (284–301) | 308 | 17 |
| Calculator | Relaunch | 285 (278–289) | 303 | 17 |

The original first-frame medians were 705 ms and 313 ms. Both applications
remain close to their first-launch timings on relaunch. QEMU saw a median
2,613 reads through Editor's first response and 2,690 on relaunch, with
10.2 and 10.5 MiB read respectively. Calculator issued 1,040 reads and
transferred 4.06 MiB in every launch. These are whole-device deltas, which
can include concurrent activity. The median polling window for the visible
first frame was 16–17 ms across the four launch cases.

In the profiled first launches, resources took **708 ms** in Editor and
**265 ms** in Calculator. From worker entry through resource completion,
the processes accumulated **483 ms** and **179 ms** parked on block I/O.
These parked times can overlap running work on another thread. Native
executable preparation took about **7 ms** per application. Editor's UI
font took **254 ms**, its regular editing font **102 ms**, and loading the
three Markdown preview styles took **319 ms**. The style phase still took
**304 ms** on relaunch. A further **108 ms** elapsed between pointer release
and Menu dispatch in traced Editor first launches, compared with **5 ms**
in Calculator. That interval warrants a lightweight check on a normal build
before assigning its cost to the launcher.

The full profile build took **969 ms** for Editor's first visible frame and
**371 ms** for Calculator's. Instrumentation, packaged image layout and
observation all contribute to the difference from the normal runs. Comparing
host and guest elapsed intervals left a median **9–10 ms** between the
correlated guest launch and host visual witness on first launch. All six
trace snapshots retained the boot entry and had zero sequence gaps or
duplicates through their last retained records.

## Storage

All three I/O trials verified the bytes. Latencies pool individual calls.
Throughput is the median of the three guest trial rates. Sequential writes
grow the file. Random writes overwrite materialized extents.

| Workload | Request | Sequential latency (ms) | Random latency (ms) | Sequential (MiB/s) | Random (MiB/s) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Ext4 first read | 4 KiB | 1.46 | 1.77 | 2.59 | 2.15 |
| Ext4 repeat read | 4 KiB | 1.41 | 1.45 | 2.75 | 2.60 |
| Ext4 first read | 64 KiB | 23.87 | 23.16 | 2.52 | 2.51 |
| Ext4 repeat read | 64 KiB | 23.37 | 23.49 | 2.53 | 2.53 |
| Ext4 durable write | 4 KiB | 64.59 | 57.87 | 0.060 | 0.066 |
| Ext4 durable write | 64 KiB | 1,017.64 | 899.18 | 0.061 | 0.069 |
| Ramfs volatile write | 64 KiB | 2.86 | 3.08 | 20.64 | 19.39 |

A repeated 1 MiB sequential read, requested in 64 KiB chunks, still issued
**1,698 device reads** and fetched **6.63 MiB** in every trial. Writing
1 MiB sequentially in 64 KiB chunks issued **5,376 writes** and wrote
**15.63 MiB** to the device. Raising the request size from 4 KiB to 64 KiB
left sequential durable throughput around **0.06 MiB/s**. QEMU recorded
**6,998 flushes** per suite, with cumulative flush service of **36.68,
30.44 and 30.34 s**, including setup and report writes. Ramfs provides
a volatile reference. Host-media throughputs depend on the backing store
and these figures use the guest's logical payload bytes.

## Allocation and demand faults

All three userspace memory trials verified zero fill, resident contents and
backing recovery. There were zero routine `DEMAND base=` records. The table
pools the 2 MiB worker observations. Each case has 48 single-thread or 192
four-thread observations across the three trials.

| 2 MiB mapping | Threads | Setup median (ms) | First touch median (ms) | Resident touch median (ms) | Release median (ms) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Committed | 1 | 0.503 | 0.044 | 0.029 | 0.027 |
| Committed | 4 | 0.593 | 0.046 | 0.024 | 0.246 |
| Demand | 1 | 0.019 | 1.074 | 0.018 | 0.027 |
| Demand | 4 | 0.051 | 39.086 | 0.019 | 0.237 |

The four-thread demand first-touch trial medians were **39.20, 38.21 and
39.10 ms**. Individual observations ranged from **35.59 to 57.78 ms**.
The earlier logged build took **1,484.77 ms** at the median. The residual
concurrent cost matches the earlier quiet comparison, which measured
**38.49 ms**. It merits a phase trace when a representative workload shows
the same contention.

The three kernel allocator runs recovered the exact frame count after all
126 batches. The CPU 0 worker's 4 KiB allocation cost was **46.4 µs** per
object with one worker and **134.2 µs** with four. Those are close to the
original **46.6 µs** and **137.8 µs**. The full evidence includes all tested
sizes and the remaining worker observations.

## Proposed priority order

| Rank | Work | Evidence and verification |
| --- | --- | --- |
| 1 | Batch ext4 writes and finish the M45a writeback path | Durable sequential writes still run at about 0.06 MiB/s. Start with multi-block transaction batching and the bounded writeback path in [FS-006](../qualification/debt/FS-006.md). Measure file copies and saves, device writes and flush counts. Compare buffered visibility and explicit durability as distinct endpoints, with crash replay and delayed-error checks. |
| 2 | Defer Editor's Markdown preview fonts until preview needs them | This is the first contained application change. The three preview styles occupy 319 ms before the first frame in the profiled build. Load them when preview opens or after the editor is interactive. Measure first frame, visible key response, first preview, and fallback for custom or incompatible fonts. [Editor resource loading](../payloads/editor.rs#L1389). |
| 3 | Reuse ext4 reads across opens and fetch contiguous extents in larger batches | Repeat reads still fetch 6.63 MiB per logical MiB, and Editor relaunch still issues about 2,690 device reads. Prototype the read side of the [M45a page cache](../milestones/45/45a.md) on read-only system assets. Count data and metadata reads separately, verify first and repeat launch, and preserve backing identity across replacement for [M46c](../milestones/46/46c.md). |
| 4 | Overlap the splash Escape interval with init | Sign-in on the provisioned raw disk is 3.75 s, with roughly one second still spent waiting before init can run. Start init and service setup during the input window and preserve the full Escape opportunity through display takeover. Compare normal and late-Escape boots at the one-second Limine setting. [BOOT-003](../qualification/debt/BOOT-003.md). |
| 5 | Reduce first-boot provisioning transactions | Provisioning the older data added roughly two seconds and 377 flush requests. Trace the administrator state publication and audit reserve funding separately. Test batching or funding at install time while preserving atomic publication, reserved audit capacity, and interrupted-upgrade recovery. Compare fresh or upgraded data with the next boot from its persisted state. [Provisioning](../payloads/init/runas_provision.rs#L79) · [Owner audit reserve](../payloads/init/runas_state_audit.rs#L45). |

Keep the four-thread demand test as a regression baseline. If a real workload
exposes the same 39 ms stall, measure lock wait, page funding, zeroing and
translation invalidation before selecting a VM change. [VM-003](../qualification/debt/VM-003.md)
tracks the separate large eager-allocation workload.

## Editor preview font follow-up

Editor resolves style paths from the layered settings at launch. It opens
the regular editing font immediately and attempts each optional style face
when a visible Markdown glyph first needs it. The window retains loaded
faces and remembers failures across preview toggles. The existing cell
metric check and synthetic bold and italic fallback still apply.

The comparison holds the ext4 batching and read cache fixed. The control
image is from `6594739e` and the deferred-font image is from `cfa56802`.
Both use the same profiled installed KVM configuration. Each image has
three fresh-guest launch trials with one Editor relaunch in each VM.

| Editor endpoint, median | Control | Deferred |
| --- | ---: | ---: |
| Menu to first frame | 108.47 ms | 98.01 ms |
| Menu to visible key response | 139.23 ms | 118.93 ms |
| Relaunch to first frame | 95.03 ms | 82.39 ms |
| Relaunch to visible key response | 116.56 ms | 102.01 ms |
| First-launch resource loading | 36.28 ms | 23.20 ms |

The control spent a median 13.44 ms loading style faces on first launch.
The historical deferred build's trace filter rejected the new font event.
The matched control includes the ext4 changes made after the original
reassessment. The [follow-up archive](../qualification/evidence/m42b/follow-up/README.md)
retains launch timings and traces in `editor-fonts-before` and
`editor-fonts-after`.

The installed face test opened the same styled text with preview hidden,
then timed the first visible styled preview from the Return key that
enabled it. It observed **75.7 ms** on the control and **75.2 ms** with
deferral. These are single observations with 30 ms screenshot polling.
The test also reopened the preview and compared the bundled Bold, Italic
and Bold Italic pixels with dedicated reference faces. Missing styles
were synthesized, a partial family retained its real Bold face, and a
configured proportional face produced the same fallback as an omitted
face. Both runs passed. The captures and preview timings are in
`editor-preview-before` and `editor-preview-after` in the
[follow-up archive](../qualification/evidence/m42b/follow-up/README.md).
The launch tests use `just profile-m42b` with `--mode launch --runs 3 --trace`.
The face tests use `just qualify-m40f-faces` with the same system and
enrolled images.

The corrected trace recorded three style font attempts for the styled-preview
test and its reopen. The two plain Editor launches in the corrected profiling
run recorded zero. Both user-event logs had contiguous sequence numbers.
Use `just qualify-m40f-faces` with `--check-profile` on a profiled image
to check the positive witness. [Corrective traces](../qualification/evidence/m42b/fixup/validation.tar.gz)

## Boot overlap and first provisioning follow-up

Installed init now starts while the splash accepts Escape. The first
graphical acquire waits for the remaining time before changing either
scanout. During first provisioning, the binding and ready updates each
use one synchronous ext4 transaction on the newly published account
database. The legacy migration, home creation and policy publication
retain their durable ordering.

The comparison uses the same enrolled legacy data and the same already
provisioned snapshot with both builds. Control `cfa56802` includes the ext4
and Editor changes. Candidate `829770d4` adds the splash and provisioning
changes. All trials used a private raw disk, enabled guest flushes, and a
one-second Limine countdown, with four KVM vCPUs and 1 GiB. Sign-in is the
greeter ready marker after its first frame.

| Data state | Control sign-in samples (s) | Candidate sign-in samples (s) | Median (s) | Device flushes |
| --- | --- | --- | --- | --- |
| Legacy, first provisioning | 4.742, 4.754, 4.778 | 3.911, 3.569, 3.536 | 4.754 → 3.569 | 286 → 222 |
| Already provisioned | 3.622, 3.595, 3.557 | 3.652, 3.267, 3.257 | 3.595 → 3.267 | 74 → 74 |

Init publication followed the Escape invitation by 15–21 ms in the
candidate and 1.017–1.022 s in the control. In the provisioned candidate
trials, graphics waited for the remaining 0.68–0.69 s. First provisioning
kept init busy past the deadline, so graphics recorded no splash wait.
First-boot writes fell from 554 to 426 and the median measured time in
device flush operations from 1.053 s to 0.788 s. The first candidate trial
in each series reached the data-mount marker 0.34–0.39 s later than its
series median. All trials are included.

Use `just profile-m42b` with `--mode boot --raw-boot --runs 3` on each
system and data fixture. The raw timing JSON, serial logs, image hashes
and QEMU configuration are in `boot-before-*` and `boot-after-*` in the
[follow-up archive](../qualification/evidence/m42b/follow-up/README.md).

The installed regression covered unattended virtio and firmware graphics,
early Escape over PS/2 and virtio, and text recovery after greeter failure.
Both the standard and profiling images accepted Escape about 850 ms into
the one-second interval and continued through sign-in to the desktop.
The provisioning harness recovered after all ten abrupt cuts and after an
injected flush error at each of the two changed writes. It preserved
conflicting account and policy state, checked the physically funded 64 KiB
audit file, and passed read-only ext4 consistency checks after recovery
at both changed checkpoints.

In a separate confirmation run, menu-to-first-frame measured 101 ms for
Editor and 94 ms for Calculator. The byte-verified workload run recorded
53.2 MiB/s for the first 64 KiB sequential read, 139.0 MiB/s and two device
reads on reopening, 0.872 MiB/s for 64 KiB synchronous writes, and
0.064 MiB/s for 4 KiB synchronous writes. Buffered 4 KiB writes reached
0.641 MiB/s including the final `fsync`. The memory benchmark also passed.
These are individual confirmation runs in `overlap-launch` and
`overlap-workloads` in the
[follow-up archive](../qualification/evidence/m42b/follow-up/README.md).

### Remaining priorities

1. Measure the cost of journal publication, home-block checkpointing and
   journal retirement separately. Three redundant barriers have been
   removed. The matched Linux test still shows a substantial gap for
   synchronous writes. [Durable-write follow-up](EXT4-IO.md#synchronous-commit-latency).
2. If first provisioning time warrants another pass, account for its 148
   additional flushes by phase. Measure migration, home creation, policy
   publication and audit funding individually before selecting another
   change.
