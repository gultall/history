# Host build and boot-time qualification

Use `just build` for the production image. It includes the
[native toolchain](M46d-TOOLCHAIN.md) on live and installed systems.
The first build needs the pinned source archives or network access.
Image builds and the standalone `payloads` command take a per-checkout lock
while they produce or consume shared staged artifacts. Different checkouts
can build concurrently. Cargo manages the kernel compilation cache.
Builds, runs, and qualification invoke the installed host tools and
propagate their errors. The main qualification manifest records the
available host tool versions. Boot-time evidence records the QEMU
version and the selected OVMF image's path and checksum. Image builds
verify the vendored IANA timezone source checksums. The system image uses
host `zic` to compile the pinned timezone rules. The Rust
`x86_64-unknown-uefi` target builds the loader shipped on the EFI System
Partition.

The image builder generates the version inputs first, then builds the kernel
and userspace concurrently. Commands and desktop applications compile and
link independently once their shared inputs are ready. The kernel build
compiles independent ACPICA C files concurrently and archives the results
in sorted source order. Packaging starts after both builds succeed.

The kernel and ordinary payloads share up to eight jobs by default.
After the kernel finishes, the native toolchain build can use all available
CPUs. On Linux the default allows 2 GiB of available memory per compilation
and reserves 4 GiB for linking, with a minimum of one job. LLVM links one
target at a time. If available memory cannot be determined, the ordinary
job budget applies. Set `GULTALL_BUILD_JOBS=4` to override both automatic
budgets, or use `1` for a serial build.

The LLVM cache tracks the pinned release, build options, host LLVM tool
versions, CMake files, patches and installed mlibc sysroot contents.
Changing the job count, editing Python comments or rebuilding identical
mlibc files under a different directory preserves cache eligibility.
The builder can import a completed SDK from the previous cache format
when the corresponding Git blob and original sysroot are still available.

When profiling, kernel and payload wall times overlap. Subtract the reported
overlap once when summing stages.

The payload builder reuses compiler and linker outputs in `build/`. Each
output has a sidecar with the command, tool and input file fingerprints.
Compiler and linker dependency reports cover sources, transitive headers,
Rust modules and linker scripts. The builder also tracks LLVM archive
members, Rust extern libraries and assembler icon bytes. It retains
unchanged generated inputs so Cargo can recognize a no-change kernel build.
It validates command metadata against the linked ELF on every invocation.

The cache is local to a checkout. A missing or invalid sidecar or output
causes that step to run again. To force a completely clean build, use a fresh
checkout with no `build/` or Cargo target directory. In particular, use
separate clean checkouts of the reference and candidate for build timing.
Keep tool versions, environment, filesystem and host workload comparable.
Production packaging runs every time, creates fresh volume identities and
uses the current payload inventory and configuration.

## Hosted C sysroot

Normal builds also require Meson, Ninja and a C++23-capable Clang. Run
`python3 tools/gultall.py mlibc` to build the same static sysroot on its
own. See the [hosted C build and qualification guide](M41a-IMPLEMENTATION.md).

## Qualification fixture images

`just build` and `just run` select the production GPT image. The kernel
requires a verified system root. Optional data-volume loss selects the
recovery shell from that root. Production `/tmp` is a volatile RAM
filesystem. Trusted role checks still compare against the separate trusted
image table.

Kernel qualification and older driver and service tools use
`build/gultall-fixture.img`. Build and launch one manually with
`python3 tools/gultall.py build --fixture` and
`python3 tools/gultall.py run --fixture`. It has a disposable writable
ext4 root and a separate RAM filesystem at `/mount` for the VFS and
fault-injection probes. QEMU snapshots the fixture on every launch. The
fixture root is on its own virtio port and selected by GPT disk and
partition GUID, leaving accessory disk failure controls on the original
ports. Tests that intentionally require RAM allocation or open-file
lifetime semantics use RAM scratch paths.

## Boot-time comparison

The independent reviewer runs this comparison during the final
[milestone metrics](../METRICS.md) step before publication.

Build the two commits and install each normal system image. Start both
installed disks from equivalent enrolled data with automatic login disabled.
Use the same host, accelerator and device configuration. With KVM on Linux
the process needs read and write access to `/dev/kvm`.

```sh
python3 tools/qualify_boot_time.py reference-installed.img candidate-installed.img \
    build/boot-qualification --reference-commit "$reference_commit" \
    --candidate-commit "$candidate_commit" --accel kvm
```

The command uses a fresh QEMU snapshot for every attempt. The installed
system and data disks retain their original bytes. QEMU starts with its
vCPUs paused. The command timestamps QMP `cont` with the host monotonic
clock and records its acknowledgement to bound the actual start. It then
observes serial output at 5 ms intervals. The checkpoints are the first
kernel entry and first graphical sign-in ready markers. Installation, VM
prelaunch and user sign-in are outside the measured interval.

`summary.json` identifies the two source commits and image hashes, host,
QEMU and firmware, and reports the median of each boot phase. Each attempt
keeps its QEMU command, checkpoint timings and serial and stderr logs.
The command collects at least five successful boots per image. It keeps
failed attempts and retries up to the configured budget.

A median slowdown of at least 10% and 250 ms triggers a fresh interleaved
confirmation. The command exits with status 2 if the slowdown repeats,
and 1 if either comparison cannot complete. Report any confirmed
regression to the founder with the medians, delta and affected phase.

## Editor launch comparison

After the boot comparison, use the same installed disks, commits, accelerator,
CPU count and memory. Use the enrolled qualification account (`user` with
password `password`) and the default desktop with Welcome enabled.

```sh
just qualify-editor-time reference-installed.img candidate-installed.img \
    build/editor-qualification --reference-commit "$reference_commit" \
    --candidate-commit "$candidate_commit" --accel kvm
```

The command interleaves five successful first launches per image by default,
reversing the order each round. Each attempt starts a fresh snapshot, signs
in, dismisses Welcome and finds Editor in the Menu. The timer starts at the
click. The probe sends `x` when the empty document appears and waits for
visible text, sleeping 10 ms between unsuccessful captures.

Each attempt retains `timing.json`, guest logs and the available `empty.ppm`
and `typed.ppm` witnesses. The `editor` section of `summary.json` reports
the medians and changes for both endpoints. Failed attempts are excluded
from the medians. An incomplete series exits with status 1.

For phase attribution, application launch, and storage and allocation suites,
use the [M42b performance baseline](M42b-PERFORMANCE.md).
