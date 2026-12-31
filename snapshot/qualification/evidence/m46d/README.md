# M46d follow-up · Standard system image

The founder requested a single system image including the native tools.
This local follow-up starts from accepted 6a0c6456. It leaves the original
tag and independent review intact.

## Build and guest checks

Ran `just build` using existing LLVM build products. Verified the patched
source files against the pinned release plus all seven patches. Restaged
with the current sysroot and compared Clang, LLD and llvm-ar byte for
byte with the reviewed stage before adding manuals. Rebuilt the other
developer tools from the cached pinned archives. A completely cold LLVM
build and source downloads were not exercised.

The resulting system image had SHA-256
`159bbed549fe90e70fd60074db58621bd02f8019b65337fa6f7a5ca9dd996459`.
On disposable copies, `just qualify-m46d --output build/ccbench/compiler`
and `just qualify-m46d --tools-only --output build/ccbench/tools` passed.
This covered C, C++, ELF shared libraries, relinking, the native syscall
checks, Lua, scanners and parsers, Samurai and all 13 manual names.
Checked executable modes and matching bytes in the installer archive.
No physical disk was written and installation on hardware was not tested.

Exercised the flash front end with device inspection and the privileged
write dispatch mocked. The real build produced build/ponderosa-system.img
with SHA-256 `fbfc77f39fb33ff23dc8c61ec151651bbecbeee1ccdd53fc3f577f93b3c77117`.
It passed prepared_image validation. Both the live tools and their
installer copies matched the guest-tested executables byte for byte.

The host tests for flash, system staging and command metadata passed
(57 tests), as did `just test-cmp`. The generated cmp entry originally
received a truncated synthetic startup record. The updated fixture passes
a v3 record with terminated argument and empty environment vectors.

## Native compilation measurements

Host vesuvius, QEMU 11.1.4 with KVM, Q35, four qemu64 CPUs with RDRAND,
4 GiB, virtio block and ext4. Linux 7.3.10 ran the Fedora Clang and LLD
23.1.8 binaries in a minimal guest. Ponderosa ran its Clang and LLD
22.1.0 ports from Terminal. Each guest used a hosted C parent with
CLOCK_MONOTONIC around posix_spawn through waitpid, checking child status.
Discarded one initial round. Medians of three subsequent runs in ms follow.
These compare complete toolchains. Compiler release, build options, system
libraries, desktop activity and filesystem caching differ.

| Operation | Linux | Unified Ponderosa |
|---|---:|---:|
| clang --version | 13.23 | 373.05 |
| Tiny C to PIC object at -O2 | 17.78 | 727.65 |
| ld.lld -shared on that object | 11.46 | 350.88 |
| Tiny C to dynamic PIE at -O2 with LLD | 46.23 | 1337.81 |
| 300 functions to PIC object at -O2 | 382.99 | 1401.67 |

The small input was a main returning zero. Each of the 300 functions
runs 32 iterations of unsigned XOR, multiplication, shifting and addition.
Neither input includes headers. The PIE ran successfully in both guests.
Local harness and logs are under build/ccbench, including bench.c,
linux-ext.log and unified/log.

## Why launch was expensive

mke2fs left holes in both large binaries. The original Clang occupied
206232 sectors for 106214168 bytes, LLD 125712 sectors for 64572664
bytes. In kernel/src/ext4.rs, accept_executable_locked requires allocated
bytes to cover file length for demand paging. Otherwise it reads a full
private snapshot. Staged crash identity also entails a full digest.

On a separate copy, reserved the missing blocks with debugfs fallocate,
checked the filesystem and verified both executables still matched the
original bytes. In these two diagnostic runs the host also sampled guest
instruction pointers, and other workloads overlapped. Median time inside
posix_spawn for clang --version fell from 7141 to 2.5 ms, and for LLD
from 4258 to 3.8 ms. Tiny compile and link fell from 18.82 to 1.76 s.
Local evidence is in pon1 and dense1. These diagnostic timings are separate
from the comparison above.

The unified image reserves backing for executable zero pages. Startup still
costs hundreds of milliseconds. Samples showed substantial virtio block
activity. The exact shares attributable to paging, filesystem, relocation,
compiler and runtime work remain unmeasured.

## Compilation follow-up after hosted process IDs

Run `just qualify-m46d --benchmark` after building the system image. The
guest compiles [the driver](../../m46d/compile_bench.c) in its writable
home. Each RESULT line in build/m46d-qualification/build.log gives the
round, operation, elapsed microseconds and microseconds inside posix_spawn.
The driver checks every exit and runs the resulting PIE. Round zero is
excluded. The host reports medians for rounds one through three.

The following runs used the same host and guest configurations as above.
Linux ran the same driver from /home/user under a small init wrapper that
mounted proc, sysfs and devtmpfs. Ponderosa used the unified image at
6d42779f, then an intermediate build with the CRC and interrupt changes,
then the full storage changes. We ran the guests separately with no
concurrent image build. Times are milliseconds. Compare columns within
this series because host speed and workload vary across runs.

| Operation | Linux | Before | CRC and interrupts | With ext4 changes |
|---|---:|---:|---:|---:|
| clang --version | 11.511 | 352.258 | 220.828 | 75.234 |
| Tiny PIC object | 11.409 | 747.483 | 453.291 | 169.417 |
| ld.lld --version | 6.667 | 277.479 | 174.033 | 34.977 |
| Link shared object | 6.748 | 341.559 | 221.813 | 111.640 |
| Tiny compile and link | 27.235 | 1251.495 | 804.997 | 440.351 |
| Run tiny PIE | 0.318 | 4.697 | 3.870 | 2.946 |
| 300-function object | 232.892 | 1339.126 | 1061.771 | 673.060 |

Queue completions on split MSI-X devices avoid full geometry checks.
One-vector devices keep the shared interrupt path. Portable slicing by
eight speeds up block CRC32C. The [root cache](../../../docs/EXT4-IO.md)
now retains more clean blocks, and the reader reuses validated extents.
These are cumulative measurements. They do not isolate the effect of
each individual change. In particular the intermediate build preceded
a small adjustment to interrupt route publication ordering.

Separate QMP sampling during a repeat of the original driver showed
under 1 MiB of extra disk reads across the last six seconds of warm
work. Remaining samples included user code, ACPI timer reads, copies,
PCI status reads and checksums. Sampling perturbs timings. The compiler
versions and system libraries still differ, so this comparison cannot
attribute all remaining latency to the kernel.

## Integration checks

Three independent reviewers covered image contents, storage and memory
performance, and hosted process identity and shell behavior through
`e917dd52`. All 2,223 staged files matched the live root and installer
archive. The storage review included 4,096 CRC comparisons against the
accepted implementation. The shell review included sanitizer checks on
the host with leak detection disabled.

`just test`, `just test-cmp`, formatting and release kernel checks passed.
KVM runs passed both M46d qualification modes, the ls color and long
listing checks, and the M22 Activation, Resize and Writable cases.
In a 768 MiB guest, a native probe touched every page of a 715,632,640-byte
anonymous mapping after the system reported 713,535,488 bytes free.
It verified zero initialization, released the mapping and compiled again.

A repeat of `just qualify-m46d --benchmark` measured warm medians of
62.024 ms for Clang startup, 154.150 ms for a tiny object, 399.451 ms
for a tiny executable and 682.607 ms for the 300-function workload.
The tiny executable took 1,251.495 ms before the optimizations. The
earlier Linux measurement was 27.235 ms with a different toolchain.

The review found that Bitblast's 64 MiB default and two 192 MiB test
roots could no longer hold the release. Bitblast now adds 25% to the
archive block estimate and rounds up to a multiple of 64 MiB. The
rebuilt image had SHA-256
`24f42ac149ad1678f1acdfe715d13259433716429187471e509faa4f11818e29`.
The split installer selected a 384 MiB root without an override.

On RAM-backed disposable KVM disks, the split install completed and the
installed root passed `e2fsck -fn`. Comparing the 2,223 developer paths
between the rebuilt live image and installed root found no differences
in bytes, link targets or modes. Both unattended and interactive UEFI
menu boots passed. A cold boot with only the installed disks mounted
the expected data partition and admitted the newly enrolled owner.

The mixed NVMe system and virtio data test passed with four vCPUs on
RAM-backed disks using `--install-timeout 2400`. It finished in under
ten minutes. The EFI selectors matched both disks. With the installer
detached and NVMe moved to a new PCI slot, the guest found the data
partition and signed in. A separate two-vCPU trial ended with SIGTERM
during copying and provided no result. The slower disk-backed trials
were interrupted in favor of the RAM-backed runs.
