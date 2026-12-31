# M42b installed performance baseline

Median sign-in was **9.35 s** on the normal installed KVM image. The
disposable loader comparison isolated **4.94 s** of that time. The normal
Editor first frame took **705 ms**, and Calculator took **313 ms**. Tracing
put most application startup time in resource loading, with substantial
block-device wait in both applications.

The [post-fix reassessment](M42b-REASSESSMENT.md) repeats the installed
workloads and records the current priorities. The historical boot-only
cohorts used QEMU snapshots with host flushes suppressed. The normal launch
cohort used a private raw disk with host flushes enabled and had a median
boot to sign-in of **11.23 s**.

## Reproduction

Build the images from the same implementation commit with the same
`SOURCE_DATE_EPOCH`. Use a quiet Linux host with KVM, QEMU, OVMF and the installed
qualification dependencies. Keep the enrolled data image constant. The
recorded trials used the manual-sign-in M40a fixture with the standard
Bitblast accounts. To make an equivalent disposable fixture, run
`just qualify-m30a --image SYSTEM --layout same --phase fresh --output build/m42b-enrollment`
with a normal installer image and use `build/m42b-enrollment/same/boot.img`.
The driver requires the standard Alice account, the shipped launcher
appearance and manual sign-in. Run from the repository root.

```sh
export SOURCE_DATE_EPOCH=1797249600
source_commit=$(git rev-parse HEAD)
enrolled=build/m40a-final-boot-candidate/boot.img
just profile-m42b-build normal build/m42b-normal.img
just profile-m42b-build trace build/m42b-trace.img
just profile-m42b-build kernel build/m42b-kernel.img
just profile-m42b build/m42b-normal.img "$enrolled" build/m42-normal-boot --commit "$source_commit" --mode boot --runs 5
just profile-m42b build/m42b-trace.img "$enrolled" build/m42-trace-boot --commit "$source_commit" --mode boot --runs 5
just profile-m42b build/m42b-normal.img "$enrolled" build/m42-loader-zero --commit "$source_commit" --mode boot --runs 3 --loader-timeout 0
just profile-m42b build/m42b-normal.img "$enrolled" build/m42-normal-app --commit "$source_commit" --mode launch --runs 5
just profile-m42b build/m42b-normal.img "$enrolled" build/m42-cadence --commit "$source_commit" --mode launch --runs 2 --capture-interval .03
just profile-m42b build/m42b-trace.img "$enrolled" build/m42-trace --commit "$source_commit" --mode launch --runs 3 --trace
just profile-m42b build/m42b-trace.img "$enrolled" build/m42-memory --commit "$source_commit" --mode bench --suite memory --runs 3 --check-splash --build-date 2026.12.14
just profile-m42b build/m42b-trace.img "$enrolled" build/m42-io --commit "$source_commit" --mode bench --suite io --runs 3
just profile-m42b build/m42b-kernel.img "$enrolled" build/m42-heap --commit "$source_commit" --mode boot --runs 3
just profile-m42b build/m42b-trace.img "$enrolled" build/m42-greeter --commit "$source_commit" --mode boot --runs 3
just profile-m42b-report build/m42-normal-boot build/m42-trace-boot build/m42-loader-zero build/m42-normal-app build/m42-cadence build/m42-trace build/m42-memory build/m42-io build/m42-heap build/m42-greeter --output build/m42-analysis.json
```

The original demand-fault logging comparison is preserved in the evidence.
To repeat that two-build experiment, use the recorded source revisions for
the logged and suppressed images. Current builds omit routine fault messages,
so the trace image now runs the memory workload with quiet demand faults.

Run the suites serially to limit contention. Each output directory is new.
The normal and trace launch runs each start from a fresh copy of the same
installed disk. The first launch follows manual login and dismissal of Welcome.
The second launch follows close and complete disappearance on the same
desktop. Boot-only trials use a fresh QEMU snapshot. The benchmark writer uses
a private raw disk with writeback caching and device flush enabled. Host caches
are left intact, so a fresh VM provides a cold guest rather than a cold host.
The kernel allocation image runs its diagnostic workload before starting init.
Exclude its boot from boot latency comparisons.

The driver saves the source commit, input and installed disk digests,
firmware digest, full QEMU command, clock bounds, block counters, serial logs,
a record of errors, and framebuffer witnesses. It reports successful samples,
their median and their range, retaining failed attempts separately. The
report script calculates raw phase intervals and statistics without
subtracting any unmeasured costs. The profiling build uses the installed application launch and ext4 storage paths.

## Interpreting the measurements

- **Boot.** The host clock starts immediately before QMP resumes the vCPUs.
  The OVMF BDS handoff and kernel entry divide firmware and loader work.
  The kernel entry marker follows initial framebuffer setup.
  Firmware serial lines are observed by the host and may arrive within the
  same polling period. From kernel entry, the host records the start of ACPI
  validation, CPU startup, filesystem mount, the splash input window, init,
  service scanning, greeter start and sign-in readiness. The profiling kernel
  timestamps ACPI completion, PCI enumeration, mounts, executable setup and
  splash completion on the shared guest clock. Block call time includes queue,
  scheduling, driver and transfer latency and can overlap on different CPUs.
- **Launch.** The host starts at the QMP Menu click, records the first visible
  application frame, sends one printable key, then records the first visible
  response. The endpoint uses the QMP capture availability timestamp. The
  observer verifies the returned pixels and retains the verification time
  separately. Editor requires pixel changes spanning multiple document rows so
  the blinking caret cannot satisfy the response. The guest records the Menu
  dispatch and descriptor lookup, native ELF load and process publication,
  worker entry, resource/font setup, draw and surface publication, input
  delivery and composition output. An active-window output span includes
  compositor drawing and graphics completion. It can overlap a publication
  syscall. The device and fault counters are diagnostic subintervals within
  these phases. Per-process CPU samples reuse the 10 ms scheduler sampling
  interval. Block park time includes waiting for completion and the subsequent
  return to the continuation. The host and guest clocks differ in epoch. Compare elapsed
  durations within each clock domain.
- **Storage.** For each fixed request size and order, the benchmark reads a
  distinct packaged ext4 extent twice. It times the data call after seeking and
  verifies every byte. An odd multiplier generates a permutation that touches
  every block once without a random generator in the measured interval.
  It writes 64 requests at 4 KiB and 16 requests at 64 KiB on disposable data
  ext4 and ramfs files, and reads back every byte. The sequential writes extend
  the file and the random writes overwrite the materialized blocks. Journaled ext4 writes return a completed durable prefix.
  Ramfs provides a memory-backed write reference. The native device counters
  identify guest cache hits and actual block traffic, and QEMU provides flush
  counts and elapsed service time. QEMU totals are per trial and include the
  surrounding shell and evidence I/O. Logical file throughput sums timed
  transfer durations alone and excludes seeks, verification and record output.
- **Memory.** The benchmark separates placement or committed mapping from
  first touch, resident touch and release at 4 KiB, 64 KiB and 2 MiB. It
  synchronizes one or four threads for each case and validates initial zero
  contents, resident contents and reclaimed backing. The kernel image measures
  batches of 32 zeroed allocations and releases at 64, 1,024 and 4,096 bytes.
  It counts physical frames and separately times free-list acquisition and
  zeroing. Per-worker durations can overlap. Subtracting free-list or zeroing
  totals from the summed user cost would double-count nested work.

The version verification uses a separate splash capture, plus `fetch` and
`/sys/summary` in the installed guest. [Official milestone metrics](../METRICS.md)
are collected separately by the independent reviewer.

## Recorded configuration

Measurements ran on vesuvius with an AMD Ryzen AI 9 HX PRO 370, Linux
7.3.8-300.fc45.x86_64, QEMU 11.1.3 and OVMF from edk2-ovmf
20261117-3.fc45. KVM ran four vCPUs with 1 GiB, q35, a firmware VGA
framebuffer, an 800×600 virtio GPU, virtio keyboards, a virtio mouse
and one virtio-blk disk. The normal and launch-trace source was
`0764d700d86077fd824ec508f8eb44ce95220919`. The benchmark image was built
at `528571f5b3820a56d5a52dd17eb240e65cbcee6c`. The kernel allocator image
was built at `d44f3ab1ed360ecced47d08caa2217266b28025b`. The supplemental
display handoff and demand diagnostics image was built at
`631a522c657b1150e7f301837776ec21399b9888`. The archive keeps
the exact hashes, enrolled disk identity, per-trial QEMU arguments and
raw records. [Evidence directory](../qualification/evidence/m42b) · [Raw trials](../qualification/evidence/m42b/raw-trials.tar.gz) · [Derived statistics](../qualification/evidence/m42b/derived.json.gz).

## Boot to graphical sign-in

| Image or configuration | Individual trials, ms | Median, ms | Range, ms |
| --- | --- | ---: | --- |
| Normal installed | 9353.4, 9375.8, 9374.2, 9326.7, 9347.9 | 9353.4 | 9326.7–9375.8 |
| Traced installed | 9622.9, 9578.8, 9597.8, 9576.0, 9578.9 | 9578.9 | 9576.0–9622.9 |
| Normal with disposable Limine timeout set to zero | 4946.7, 4416.6, 4394.9 | 4416.6 | 4394.9–4946.7 |

The normal image spends a median **5,167 ms** between OVMF's boot-entry handoff
and the kernel entry marker. In the diagnostic series, changing only the
timeout in the disposable installed EFI partition reduced median time to
sign-in by **4,937 ms (53%)**. The measured installed image specified five
seconds in Limine. New Bitblast installs and generated system and hardware USB
images use an interruptible one-second countdown. Another **1,003 ms** is an explicit kernel splash input
window, measured from the end of init executable construction immediately
before the wait through timer return. No block operations completed during
that window. Together these waits account for roughly six seconds of the measured installed
sign-in time.

| Normal boot phase | Median elapsed, ms |
| --- | ---: |
| Resume request through OVMF boot-entry handoff | 505.5 |
| OVMF handoff through kernel entry marker | 5167.0 |
| Early kernel entry through start of ACPI validation | 83.7 |
| ACPI, early device work and PCI discovery through SMP startup | 173.4 |
| SMP setup through start of volume mounts | 114.4 |
| Mount start through data mounted marker | 15.3 |
| Data mounted through opening splash input window | 20.6 |
| Splash input window through init publication marker | 1014.1 |
| Init publication through first init stage | 15.4 |
| Init seat setup through service scanning | 20.6 |
| Configuration and services through greeter start | 418.7 |
| Greeter start through graphical sign-in ready | 1796.1 |

Host polling can observe multiple events in one pass. Each table entry is the
median of paired deltas from individual trials and the sum can differ from the
median end-to-end total. Guest monotonic checkpoints put the complete volume
mount phase at **26.4 ms**, comprising 92 block reads, one write and two
flushes in each traced boot. The block callers spent **14.5 ms** parked in that
interval. Init executable construction used **7.0 ms** including **2.7 ms**
parked over 18 reads. These I/O intervals sit inside their respective phases.
The traced image took **225.5 ms (2.4%)** longer to reach sign-in at the median.
This is the combined measured effect of instrumentation and building the
profile package, including differences in installed root layout.

The greeter trace points to a second major delay after the policy waits.
The main trace measured **1.51 s** from greeter worker entry to font loading,
then **163 ms** for the font and **4.9 ms** for first paint. The supplemental
boot checkpoint timed **1,553.3, 1,547.1 and 1,564.3 ms** inside
`separate_graphics_started`, where the graphics worker restores the firmware
text console and replays boot output before returning from display acquisition.
The global block-park total advanced by at most **0.73 ms** during replay.
This identifies the firmware console work that gates the first greeter frame
on the two-display QEMU configuration. The checkpoint covers the replay and
associated scanout work together. The current virtio graphics path hands off
firmware replay to a separate worker after the first frame is presented.
[Graphics handoff](../kernel/src/graphics.rs)
· [Framebuffer console replay](../kernel/src/framebuffer.rs)

### Follow-up boot measurements

Three installed KVM boots per build used four vCPUs, 1 GiB and the same
enrolled data image. The control (`efa21954`) kept synchronous replay and
used a one-second Limine override. The updated build (`ed35683a`) used its
generated one-second setting and started replay after the first virtio frame.

| Build with one-second Limine countdown | Time to sign-in per boot, ms | Median, ms | Median greeter start to sign-in, ms |
| --- | --- | ---: | ---: |
| Synchronous firmware replay | 6108.9, 6115.8, 6077.6 | 6108.9 | 2088.6 |
| Firmware replay after the first frame | 4122.6, 4088.3, 3991.9 | 4088.3 | 297.8 |

The median firmware-handoff-to-kernel interval was 1.20 s in both builds.
The graphical regression verified the firmware transcript, PS/2 and virtio
Escape, firmware graphics and text fallback on KVM.

## Kernel allocation

The kernel-only suite completed three boots with seven batches per
size/concurrency combination. Each worker owns and releases 32 allocations
per batch. The table reports the CPU 0 worker's median per-object latency.
Secondary worker records and the per-batch frame counts and times are in the
raw serial logs. Across all 126 batches the free-frame count returned to the
same value after releasing the allocations.

| Object size | Allocation, one worker (µs) | Allocation, four workers (µs) | Release, one worker (µs) | Release, four workers (µs) |
| --- | ---: | ---: | ---: | ---: |
| 64 B | 1.93 | 5.26 | 0.48 | 0.99 |
| 1 KiB | 16.48 | 47.65 | 0.49 | 0.94 |
| 4 KiB | 46.64 | 137.81 | 0.48 | 0.93 |

For 4 KiB, timed physical free-list acquisition and zeroing were about
**15.1 µs** and **15.9 µs** per frame with one worker, and **38.2 µs** and
**38.0 µs** across the workers at four-way concurrency. These costs include
instrumentation and scheduling on KVM. Allocation owns the returned slab slot
or page until Drop. The benchmark compares live allocations within a batch and
checks the free-frame count after completion. The global totals sum concurrent
worker service times and therefore should not be interpreted as elapsed time.

## Application launch

The normal image completed five independent first launches and five relaunches
per application. Each Editor response showed the printable `x` in the new
document and each Calculator response changed the visible zero to `7`.
The normal QMP capture RPC took about **2.6–2.7 ms** at the median and
frame inspection about **0.2 ms**. The median interval from the last negative
capture request through the first positive capture reply was approximately
**16 ms** with a 10 ms inter-capture sleep. Timing a frame at the end of this
window includes host observation latency.

| Application | Launch | First visible frame, median (ms) | Click to visible key response, median (ms) | Key request to response, median (ms) |
| --- | --- | ---: | ---: | ---: |
| Editor | First after sign-in | 705.3 | 735.3 | 31.2 |
| Editor | Relaunch | 683.0 | 712.7 | 31.1 |
| Calculator | First after sign-in | 312.6 | 338.7 | 29.4 |
| Calculator | Relaunch | 302.5 | 326.4 | 29.4 |

The five Editor first-frame observations were 716.1, 710.8, 705.3, 700.8 and
696.4 ms. Calculator's were 312.6, 289.3, 339.3, 322.3 and 304.2 ms.
Relaunch trials had ranges of 655.4–711.7 ms for Editor and 292.3–321.2 ms for
Calculator. The renderer also processed the launcher dismissal and pointer
movement. The accepted visual endpoint requires the foreground window's own
document or display.

The launch-trace image reached Editor's first frame in **934.5 ms** and
Calculator's in **374.2 ms**. These are **229.1 ms** and **61.7 ms** above the
normal first-launch medians. Instrumentation, root image layout, and
observation all contribute to the comparison. Use the normal row for the user
latency baseline and the traced run to locate work and waits.

| Traced first launch phase | Editor median (ms) | Calculator median (ms) |
| --- | ---: | ---: |
| Menu dispatch through native spawn entry | 7.7 | 6.5 |
| Executable lookup, backing setup and load | 6.5 | 6.6 |
| Publication through application worker entry | 16.3 | 3.0 |
| Worker entry through the start of resource loading | 23.8 | 17.2 |
| Resource and font initialization | 721.0 | 275.5 |
| Application drawing | 10.1 | 8.6 |
| Draw completion through compositor frame start | 39.4 | 40.3 |
| Compositor frame through graphics completion | 2.2 | 1.8 |

These rows omit short boundaries and are independent medians. Adding
nonoverlapping guest intervals per trial through the first app-targeted
compositor frame left a median host-minus-guest remainder of **9.9 ms** for
first Editor launch and **10.6 ms** for first Calculator launch. That remainder
includes transport and observation, and the guest compositor marker is
correlated with the visible witness by application and event order. Marker
and capture clocks have distinct epochs, so the calculation compares
durations. The visual witness provides the host observation time.

For Editor, the first resource phase included **254 ms** for the UI font,
**100 ms** for the regular editing font, **346 ms** for the three preview
styles, **10 ms** for emoji and **14 ms** for font settings. From worker
entry through resource completion, the Editor process accumulated **484 ms**
parked on block I/O and about **310 ms** of scheduler-sampled CPU time.
Calculator accumulated **186 ms** parked and about **70 ms** of sampled CPU
time. The CPU estimate is quantized in nominal 10 ms samples and sums all
threads. Parked and running intervals may therefore overlap across threads.
They describe what contributes to the phase rather than a partition of wall
time. First-launch fault-handler unions were around **89 ms** for Editor and
**54 ms** for Calculator, already included in the launch phases. The inferred
fault interval contains anonymous and executable faults, including block
waits inside some faults. Resource loading remained the longest traced
phase on relaunch at **718 ms** for Editor and **271 ms** for Calculator.
The normal QEMU device counted a median **2,695 reads** during Editor
first launch and **2,618** on relaunch, over 10 MiB in each case. Calculator
issued **1,040 reads** in every normal first launch and relaunch. These are
whole-device deltas across the observed launches, including concurrent
activity. Read latency and block-traffic amplification in the storage
workload explain why this volume matters. The traces put the wait in
resource loading even when executable construction takes under 10 ms.

The input probe reached the compositor from the seat in about **0.05 ms** at
the median. From guest input receipt to the associated app-targeted frame the
median was **19.2 ms** for Editor and **11.9 ms** for Calculator on first
launch. The visual witness still defines the observed endpoint. Increasing
the host capture sleep from 10 to 30 ms moved median first-launch key
response observation to **37.6 ms** for Editor and **38.3 ms** for Calculator.
The slower observer also sampled a different, small cohort and put less load
on the VM. Its first-frame timing cannot isolate the direction or magnitude
of capture overhead. The raw timestamps expose both the actual capture
cadence and the RPC and pixel-check durations.

All six final trace transcripts retained the first boot record and contained
no gaps or duplicate sequence IDs through the last retained user or fault
record. The kernel log is a bounded snapshot. Events that arrive after the
snapshot opens are beyond that boundary.

## Userspace memory

All three memory trials completed. Each case used 16 synchronized iterations
at the stated concurrency and checked zero contents on first touch, resident
contents on second touch, and backing returned after release. The following
medians pool the individual worker observations across the three trials.
The small values include the guest clock and syscall overhead.

| Mapping | Size | Threads | Setup (ms) | First touch (ms) | Resident touch (ms) | Release (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Committed | 4 KiB | 1 | 0.030 | 0.017 | 0.018 | 0.030 |
| Committed | 4 KiB | 4 | 0.048 | 0.041 | 0.033 | 0.154 |
| Committed | 64 KiB | 1 | 0.042 | 0.024 | 0.018 | 0.030 |
| Committed | 64 KiB | 4 | 0.060 | 0.045 | 0.034 | 0.156 |
| Committed | 2 MiB | 1 | 0.516 | 0.045 | 0.031 | 0.034 |
| Committed | 2 MiB | 4 | 0.567 | 0.049 | 0.030 | 0.231 |
| Demand | 4 KiB | 1 | 0.021 | 34.093 | 0.016 | 0.025 |
| Demand | 4 KiB | 4 | 0.088 | 69.449 | 0.016 | 0.181 |
| Demand | 64 KiB | 1 | 0.017 | 183.085 | 0.016 | 0.020 |
| Demand | 64 KiB | 4 | 0.115 | 657.474 | 0.016 | 0.168 |
| Demand | 2 MiB | 1 | 0.030 | 382.524 | 0.020 | 0.030 |
| Demand | 2 MiB | 4 | 0.110 | 1484.769 | 0.022 | 0.299 |

The committed setup includes acquiring and zeroing backing. The demand
setup records placement and pays for backing at first access. In the baseline
image, the kernel printed a diagnostic at each power-of-two fault count while
the region was locked. Each logged trial emitted 1,280 such records. The large
difference between demand first touch and the resident pass includes the diagnostic
cost as well as fault handling. At 2 MiB the range was **364–403 ms** for
one thread and **1344–1595 ms** for four concurrent threads.

At 2 MiB each iteration returned at least 90% of its expected data backing
as measured from the resident point to release. The installed system's free
memory counter includes all kernel and desktop activity. Relative to the
pre-iteration point, it sometimes moved in either direction, so the guest
check asserts recovered backing within that allowance. The kernel allocator
suite provides the exact isolated frame-count check.

The supplemental image suppressed only the existing power-of-two demand
diagnostics for this comparison. Both installed memory trials passed and
emitted zero `DEMAND` records. Median 2 MiB first touch fell from
**382.52 to 1.04 ms** for one thread and from **1,484.77 to 38.49 ms** for
four threads. The single-thread 64 KiB case fell from **183.09 ms to
0.047 ms**. The large change follows removal of synchronous logging from
the fault path. The remaining concurrent cost includes faults, allocation,
zeroing, page-table changes, shared-address-space contention and scheduling.
Attributing the remaining 38.49 ms to any one mechanism requires a finer
concurrency trace. The quiet variant serves as a diagnostic comparison image.


## Storage

All three installed I/O trials passed byte verification. Latency is the
median across all samples at each size and order. Throughput is the
median of the three trial rates.

| Workload | Request | Sequential latency (ms) | Random latency (ms) | Sequential (MiB/s) | Random (MiB/s) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Ext4 first read | 4 KiB | 1.507 | 1.571 | 2.573 | 2.200 |
| Ext4 repeat read | 4 KiB | 1.473 | 1.473 | 2.583 | 2.604 |
| Ext4 first read | 64 KiB | 25.365 | 23.954 | 2.402 | 2.519 |
| Ext4 repeat read | 64 KiB | 23.996 | 23.571 | 2.478 | 2.599 |
| Ramfs readback | 4 KiB | 0.163 | 0.163 | 18.723 | 13.573 |
| Ramfs readback | 64 KiB | 2.879 | 2.612 | 21.090 | 22.041 |
| Ramfs volatile write | 4 KiB | 0.165 | 0.165 | 18.491 | 13.845 |
| Ramfs volatile write | 64 KiB | 2.785 | 2.564 | 20.084 | 20.542 |
| Ext4 durable write | 4 KiB | 63.125 | 55.524 | 0.061 | 0.070 |
| Ext4 durable write | 64 KiB | 1024.740 | 899.566 | 0.061 | 0.070 |

A 1 MiB repeated ext4 read at 64 KiB per request generated 1,698 block
reads and 6,955,008 block bytes in each trial for both read orders. A
repeated 256 KiB read at 4 KiB per request generated a median 387 block
reads and 1,585,152 bytes. The repeated file passes still exercised the
guest block path. Ramfs readbacks accessed resident memory and the
whole-device totals during those passes included unrelated background
activity. Host page cache remained warm, so guest device requests do not
identify physical host-media reads.

Sequential ext4 writes materialized new blocks. Random writes overwrote
already allocated blocks and verified a different byte pattern. The median
64 KiB sequential call was about sixteen times the 4 KiB call, with nearly
identical throughput. For each 1 MiB sequential workload the guest reported
5,376 block writes and 16,384,000 written bytes. QEMU recorded **6,998**
flushes per complete I/O trial and spent **30.0–30.2 seconds** in flush
service across each trial, about **4.3 ms per flush**. Those counters include
setup and report writes. They quantify the device contribution but do not
subtract cleanly from the application call because the guest performs queue,
journal, copying and checkpoint work around the device operations. The
ext4 path returns durable prefixes, and ramfs supplies the volatile
memory-backed comparison.

The application and boot results put these storage costs in context. The
normal launch read traffic remained high on relaunch, consistent with the
repeat-read measurements. Editor font loading spent hundreds of milliseconds
parked on block completion. By contrast, mount and init ELF loading together
occupied about 33 ms in the profiled boot. The committed user-memory case took
about 0.5 ms to prepare 2 MiB with one thread, and the startup trace leaves
considerably more room in resource reads than in the measured allocation path.
The memory microbenchmarks identify separate sensitivities when fresh demand
regions are populated or several workers allocate at once.

## Failures observed during tool development

The final primary boot, launch, storage, and memory series completed
successfully. Early exploratory trials exposed unavailable hosted
`pread` and `unlink` operations, hosted opens of device reports, and a
kernel benchmark clock read before initialization. The probes now use the
supported native operations where required and the allocator timestamps begin
after the shared clock is available. The first uncompressed klog retrieval
timed out. The stream now passes through gzip before the guest writes
the evidence file.

A separate exploratory 64 KiB random-write workload into a newly created,
sparse file reached the 240-second observation deadline. Its partial data
includes the first request growing a hole. The final random-write design
overwrites materialized extents so the requested access order can be
measured independently of hole growth. The timeout's underlying cause
remains unverified.

## Original proposed technical debt

| Rank | Subsystem and user effect | Evidence and next verification |
| --- | --- | --- |
| 1 | Installed boot policy delays every unattended sign-in | The disposable loader comparison removed 4.94 s at the median. The default countdown is now one second and remains interruptible. [BITBLAST-004](../qualification/debt/BITBLAST-004.md) documents the policy. [BOOT-003](../qualification/debt/BOOT-003.md) covers the separate splash-window overlap opportunity. |
| 2 | Editor and other graphical applications repeatedly wait for fonts and file reads | High confidence for phase and I/O cost. Editor spent 721 ms in traced resources and Calculator spent 275 ms. Trace font-file reads individually, then compare deferred resource initialization or reusable immutable file data under the same settings. Recheck the Menu-to-response endpoint, block counts, parked time and font correctness, including custom faces and first versus repeat launch. [FS-005](../qualification/debt/FS-005.md) records a prior, closed cause of block amplification. |
| 3 | First display handoff and greeter startup delay graphical login | The supplemental checkpoint measured 1.55 s restoring the firmware text console and replaying boot output during acquisition. The separate firmware replay worker now starts after the first successful virtio present. |
| 4 | Ext4 journal and flush amplification slows large saves and shell output | High confidence for the measured workload. QEMU recorded 6,998 flushes per trial, and 64 KiB durable calls provided approximately the same throughput as 4 KiB. Compare batching and writeback with independent visibility, durable completion, byte verification and recovery measurements. The existing [FS-006](../qualification/debt/FS-006.md) gate already covers the writeback contract. The sparse-growth timeout merits a separate traced investigation before attributing it to journal cost. |
| 5 | Demand faults and concurrent frame funding add latency during memory growth | High confidence for the diagnostic output cost. The 2 MiB four-thread median fell from 1.48 s to 38.49 ms in the quiet comparison. Routine fault messages have been removed. Use the quiet baseline to measure the remaining contention. Verify resident contents, exact kernel reclamation and the user backing-recovery witness. [VM-003](../qualification/debt/VM-003.md) tracks eager allocation cost. |

These priorities are proposed for the founder's review. Existing milestone
gates and assignments continue to apply.
