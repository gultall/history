# M38a System resource monitor and `fetch`

**Status:** The founder approved the platform, process controls and front ends
for execution. The base is accepted M37a at
`d159b9d16f5aad83376a1bb18be12ee6d220e5fb`.
[M38a scope](../milestones/38/38a.md)

## Field ownership and presentation

| Field | Authoritative source and ordinary access | Units and unavailable behavior |
| --- | --- | --- |
| OS release | `fetch` reads `/etc/version.jsonc` using normal VFS rights. The build packages the same bytes that supply the early splash label. | Printable ASCII `label` from the existing strict JSON version-1 schema. Missing, unreadable, oversized or invalid metadata displays **Unavailable**. |
| Uptime | `fetch` reads the kernel boot epoch with the existing `monotonic_time` syscall. The same clock supplies `/sys/uptime_ns`. | Unsigned nanoseconds, displayed as elapsed days, hours, minutes and seconds. The supported ABI has no error result. Zero is valid and equal successive reads are allowed. |
| CPU model | Architecture code captures the bootstrap CPU's extended CPUID brand string once. `fetch` reads it from `/sys/cpu/summary`. | Up to 48 printable ASCII bytes after stripping NUL padding and surrounding spaces. Missing leaves, an empty brand or invalid bytes make the model **Unavailable**. In a VM this is the guest-visible brand. |
| Online CPUs | Architecture startup owns online state. `fetch` reads the count of CPUs acknowledged online after timer setup from `/sys/cpu/summary`. | Logical CPUs. An unavailable sample is distinct from a valid count. No topology multiplier. |
| Total memory | The frame allocator counts all complete pages admitted from the usable memory map plus pages actually reclaimed from the loader. Both consumers read the system summary. | Bytes of allocator-managed RAM, whether free or in use. Firmware, MMIO and permanently reserved pages are outside the pool. |
| Available memory | The frame allocator samples its free-page count under the same lock as its total. Both consumers read the same field. | Bytes immediately free in the allocator. This initial definition excludes memory that might later be reclaimed. An unavailable pair displays **Unavailable**. Zero free bytes is valid. |
| Overall CPU | Scheduler timer entry classifies samples on each online logical CPU. Resource Monitor compares two readings from `/sys/cpu/summary`. | Percentage of samples that were busy across the online CPUs. The first sample, an invalid sample or an interval with no new samples displays **Unavailable**. |
| Processes | The kernel's publish and retirement paths own membership. Resource Monitor enumerates the observation registry. | Boot-unique process ID and a bounded executable name when visible. An empty successful scan and an unavailable scan have distinct UI states. |
| Per-process CPU | The scheduler charges a busy sample to the process owning the interrupted thread. Resource Monitor compares readings for the same process ID. | Estimated percentage of one logical CPU. Concurrent threads can exceed 100%. A new row or an invalid interval displays **Unavailable** for CPU. |
| Per-process memory | The VM space maintains its count of committed, present user leaf mappings. Resource Monitor reads the counter in the process row. | Resident mapped bytes. Zero is valid. Shared pages count in each address space that maps them, so process rows cannot be added to obtain physical RAM use. |
| Disk capacity and I/O | The whole-device block implementation supplies geometry and boot-lifetime counters to `/sys/disk/<id>/stats`. | Bytes, logical block size in bytes, and counts of successful block-layer operations. Disk activity is derived from counter deltas. |
| Filesystem space | The VFS view that supplies `df` owns mounted filesystem capacity and free space. | Bytes per mounted filesystem. Backends without capacity data report **Unavailable**. |

Resource Monitor displays per-disk read and write throughput and operations per
second. It samples each disk about once a second and computes each rate from
the counter delta divided by that disk's elapsed monotonic sample time. Use
binary byte units with explicit labels. Zero means an observed interval with
no successful I/O. A first sample, changed disk identity, counter regression,
or inaccessible sample displays **Unavailable** until a valid pair exists.
Disk capacity and mounted filesystem space have different owners. The Disk I/O
view displays capacity for the selected whole disk and labels the `/` and
`/data` space figures by mount when those filesystems are on that disk. `df`
accepts other paths. [Version handoff](M12c-IMPLEMENTATION.md#authoritative-version-and-early-handoff) · [Existing clock contract](SYSCALLS.md#calls-3940-wait-and-monotonic-clock) · [Filesystem reporting](../payloads/commands/df.c)

### Battery

The Battery tab appears when `/sys/battery` reports a present battery. The chart
plots timestamped charge observations over the last minute and leaves gaps where
telemetry is unavailable. Repeated reads of one firmware observation do not add
points. Power uses the rate directly for energy units and multiplies current by
present battery voltage for charge units. Estimates use remaining capacity for
discharge and the difference from last-full capacity for charging, divided by a
fresh, nonzero rate in matching units. An estimate describes the current rate and
may change as the hardware draw changes. [Battery report contract](M44-IMPLEMENTATION.md#userspace)

## Observation interface

Mount a read-only, kernel-owned virtual filesystem at the reserved `/sys`
path. Use the existing file and directory ABI. `fetch` and Resource Monitor
read the same versioned memory and CPU summaries. The VFS retains normal lookup
and authorization rules. Installs supply the mount point and legacy ramfs
bootstrap creates it.
Each report file is one UTF-8 JSON object with a `"version":2` field.
Collections are arrays within the object and may be empty. Numeric counters
are unsigned 64-bit integers. Unavailable fields are JSON null. A missing
path or denied access uses normal VFS errors. Values never
come from log parsing or hardware probes triggered by reads. [Filesystem layout](fs_layout.md) · [Existing virtual namespace setup](../kernel/src/filesystem.rs)

| File or directory | Proposed contract |
| --- | --- |
| `/sys/summary` | Fields `sampled_at_ns`, `memory_total_bytes`, and `memory_available_bytes`, sampled as a pair. `kernel_release` is derived from the authoritative milestone label. `build_date` is the early splash build date. `architecture` identifies the running kernel target. |
| `/sys/hardware` | Boot-time SMBIOS identity and chassis type. See the [M43d report contract](M43d-IMPLEMENTATION.md). |
| `/sys/battery` | Timestamped presence, charge state, capacity, rate, voltage, and AC status from the runtime ACPI worker. See the [battery report contract](M44-IMPLEMENTATION.md#userspace). |
| `/sys/cpu/summary` | Fields `sampled_at_ns`, `cpu_model`, `online_cpus`, `physical_cores`, `ungrouped_cpu_ids`, `cpu_samples`, `busy_samples`, and `cpu_sample_period_ns`. CPU counters are coherent per logical CPU and summed across the online set. `physical_cores` is null if the full physical grouping is unknown. |
| `/sys/cpu/core<N>` | An identified physical core with its boot-local `core_id`, `package_id`, `core_type` where known, and a `logical_cpus` array. Each member includes the kernel logical CPU ID, counters, and separate hardware-advertised and kernel-enabled sets of documented features. Derive grouping from validated topology and sample features on the owning logical CPU. |
| `/sys/cpu/ungrouped` | A `logical_cpus` array for CPUs whose physical core cannot be identified, with the same logical CPU fields as the per-core array. Those CPUs still contribute to the online count and aggregate activity. |
| `/sys/processes` | The `processes` array entries in ascending PID order contain `pid`, `sampled_at_ns`, `cpu_samples`, `resident_bytes`, `threads`, `owner_scope`, `can_terminate`, `termination_context`, `name`, and `name_state` (available, truncated, withheld or unavailable). `owner_scope` is `self`, `system`, or `other`. `can_terminate` is advisory. The kernel evaluates authority again when a request arrives. Retain at most a 64-byte leaf name per process. Escape invalid text and control bytes before display. Starting in M38c, `termination_context` is `ordinary`, `compositor` for a registered signed-in compositor, or `init` for bootstrap init. |
| `/sys/disk/<id>/stats` | Fields `sampled_at_ns`, `capacity_bytes`, `logical_block_bytes`, `read_operations`, `write_operations`, `read_bytes`, `write_bytes`, and the published `device_name` when available. A boot-local ID keys the whole device from publication through retirement. Removable attachments use a fresh `<device>-<sequence>` ID while `device_name` carries the reusable device name. |
| `/sys/uptime_ns` | The `uptime_ns` field is unsigned nanoseconds since the kernel monotonic epoch. Open again for a fresh measurement. |
| `/sys/iomem` | The `ranges` array contains physical byte ranges as start inclusive and end exclusive. The object also has `status` set to `available` or `incomplete`. Label boot memory classifications and known kernel-owned device apertures from the retained boot inventory and checked mapping or driver registrations. An overlapping aperture is a separate record. |
| `/sys/ioports` | The `ranges` array contains known x86 I/O port ranges as start inclusive and end exclusive, with the owning subsystem. The object also has `status` set to `available` or `incomplete`. Use fixed platform resources where the kernel uses them and validated firmware or bus resources where the drivers acquire them. Coverage is limited to reported owners. |
| `/sys/interrupts` | The `routes` array contains configured routes from their owners. Report source, vector, target CPU or CPUs, and mask state where known. For I/O APIC routes include the GSI and type and polarity where known. MSI-X and local APIC routes use their own types and omit ISA-only fields. |

Each open of a short report produces stable bytes through EOF. Generate large
reports in bounded chunks using per-open iteration state and existing stream
read semantics. Sequential reads pass offset zero, as for existing device
streams. A process open records its upper PID and keeps only a bounded
cursor and staging chunk. A shared handle shares the sequential cursor. A
fresh open restarts the scan. Commit the cursor after delivering bytes so a
failed copy can be retried. Perform formatting and user copies after releasing
hardware and index locks. Use fallible storage for per-open state, release it
on close, and use the existing cancellation and invalid-buffer contracts.
An interrupted or failed report read has an explicit error.
All logged-in users can read the hardware maps and raw ACPI tables.
Process streams retain the opening viewer identity across handle transfers.
Report an unavailable source explicitly and document partial inventory coverage
so the absence of an entry cannot be used as proof of an unassigned resource.
[Retained boot map](../kernel/src/boot.rs) · [IRQ route ownership](../kernel/src/ioapic.rs) · [Existing open descriptions](../kernel/src/device.rs)

## Kernel ownership and concurrency

**CPU accounting.** Use the existing independently calibrated periodic local
APIC interrupt (nominally 10 ms) as the sampling point. Sample the interrupted
continuation before tick maintenance or a scheduler switch. An idle continuation
is idle. An ordinary task or kernel worker is busy. Time observed in a syscall or
fault continuation counts toward the owning process. Kernel workers affect the
overall number. User threads of the same process add to a single atomic process
counter. Migration needs no handoff charge because each sample belongs to the
task still owned by the CPU taking that sample. Total and busy counters are
published as a coherent pair per CPU. The local IRQ-only writer advances either
the busy or idle counter. Readers read busy, idle, then busy again, up to three
attempts, and accept the pair only when the busy counter stayed constant.
An unreadable or exhausted pair reports both counters as null for that CPU and
invalidates the aggregate. No extra clock I/O,
allocation, wakeups or global lock occur at timer entry. [Online publication and timer calibration](../kernel/src/arch.rs) · [Scheduler entry](../kernel/src/task.rs)

For each refresh, overall CPU is `100 × Δbusy / Δsamples`, summing only online
CPUs. Per-process CPU is `100 × Δprocess_samples × nominal_period_ns / Δelapsed_ns`
using that row's monotonic timestamps. Use widened intermediates and reject
regressing counters or invalid intervals. At a roughly one-second refresh this
estimates sustained load. Subtick bursts, tick deferral, guest scheduling and
phase-aligned periodic work can bias it. IRQ work done while interrupting idle
may fall between samples. The UI and manual describe these as sampled usage.
Unsupported or exhausted counters mark the affected result unavailable instead
of wrapping. Physical qualification measures delivered sampling on the actual
online population, including the hybrid ThinkPad. [Registered monotonic clock sources](../kernel/src/clock.rs) · [ThinkPad gate](THINKPAD-HARDWARE.md#m38a-m46a-and-m56a-cpu-and-memory)

**Memory accounting.** Extend the allocator's existing frame lock with the pool
total, updated only when a new frame is admitted. Read total and free together.
In each VM space publish a resident user leaf count at the successful mapping
transaction boundary. Cover image, startup and user stacks, committed anonymous
pages, populated demand pages, and mapped shared surfaces. Include each mapped
leaf once. Exclude reservations, unpopulated demand pages, page tables and
supervisor mappings. Failed transactions leave the count unchanged. Release
updates the count at the VM transaction boundary after acknowledged translation
retirement. Keep the count atomically readable without acquiring another
process's VM lock or traversing its page tables. The VM mapping and backing
ownership rules remain authoritative. [Frame and VM ownership](../kernel/src/memory.rs) · [Graphics backing lifetime](GRAPHICS-SURFACES.md#kernel-backing-lifetime-and-write-revocation)

**Process membership.** Use the initial thread's existing boot-unique task ID as
the PID, set once before first runnable publication. Maintain a read-only
observation index of published userspace processes keyed by PID. Preallocated
balanced index links allow bounded lower-bound seeks even
after a cursor process exits. Include bootstrap init and normal and delegated
spawns. Include blocked and stopped processes until their last executing thread
commits retirement. Exclude private construction, kernel workers and processes
whose last thread has retired. Insert during the existing infallible runnable
commit, with the destination queue still locked through insertion. Unlink at the
last thread's exit admission while that thread still pins the owner. Keep
shutdown admission's existing membership and authority rules. [Spawn publication](../kernel/src/task.rs) · [Thread retirement](../kernel/src/threads.rs) · [Power admission](../kernel/src/power.rs)

Private links have no process reference. Runnable publication binds a shared
reference to the fully initialized process. The index lock protects that
reference and the links for scalar row copies. Last-thread retirement removes
the link and releases its reference while the retiring task still pins the
process.
The index lock is innermost under the existing destination queue lock on
publication and the membership lock on retirement. Report reads copy scalar
rows under the lock without taking references or performing VM access or I/O.
Termination pins its selected target under the index lock and releases the lock
before invoking cancellation. A staging step uses a lower-bound seek for one
successor. One scan never repeats a PID and includes processes that
stay published for the scan. Concurrent exits can disappear before their row
is read, and concurrent launches may appear in this scan or the next. The
initial high-water PID keeps later higher PIDs from extending the scan. Report
reads do not prolong a process's resource lifetime.

**Visibility.** An ordinary caller may observe the system summary plus opaque
PIDs, sampled CPU and resident mapped bytes for live userspace processes. For
applications, show the leaf name for the caller itself and processes in the
same login with the same effective account. Publish canonical labels for
bootstrap `init` and its direct, account-free launches of recognized system
service images (`compositor`, `greeter`, and `runasd`). The kernel verifies
the packaged executable image for these children and assigns the label
before publication. Service labels do not come from paths or arguments and
are not inherited. These rows retain the **System** owner scope. Other rows
outside the caller's account scope display **Name withheld**. M38c assigns
these labels to protected init service launches using their kernel-issued
roles. The kernel also exposes the boot-wide crash consumer as `crashd`.

Bind the process report reader to the opening subject and recheck it before
delivering staged bytes. Capture an application's leaf name from the admitted
launch subject before publication, including the requested script leaf for
interpreted launches. Keep the bounded name as display metadata. It conveys
no identity, path or authority proof. Render control bytes or invalid text
safely. The interface returns no
arguments, paths, credentials, handles, address data or user-controlled process
memory. The visibility policy applies independently of termination authority.
[Session and effective authority](M37a-DESIGN.md)

**Process control.** Provide an explicit native process termination operation
for Resource Monitor and a future shell command. The caller supplies the
boot-unique PID from the report. Resolve and pin the exact live process and
release the observation index before invoking existing termination machinery.
An ordinary caller can end an application only within its active login and
effective account. Apply an explicit policy for an active effective
Administrator ending another user's process. Protect critical and system
infrastructure processes and retain init's service supervision. M38c
applies ordinary account and session authorization to the registered
signed-in compositor, including while it owns its input domain. Resource
Monitor asks for confirmation and warns that ending it closes the login.
A target that
retires before the request wins returns a stale-target error. A successful
request means cancellation was accepted. Process retirement and cleanup occur
through the existing asynchronous path. A live process disappearing from the
report is the UI's indication that it retired. Define the syscall contract and
maintain the syscall reference and both SDKs with its implementation.
[Existing retirement path](../kernel/src/threads.rs)

**Disk accounting.** Update per-disk statistics once after each successful
whole-device read or write, using the accepted byte count. Count logical calls
at the block boundary consistently across NVMe and virtio-blk. Partition spans
forward to the whole-device owner. Filesystem cache hits, failed calls and
driver retries do not increment these success counters. Successful writes and
durability remain separate under the flush contract. Publish a coherent
counter tuple for each disk and take a monotonic timestamp adjacent to copying
it. Keep its short statistics lock out of controller I/O and IRQ waits. A
report read makes no storage request. On disk
replacement use a fresh boot-local ID and a new rate baseline. [Block device and span contracts](../kernel/src/block.rs)

**Platform reports.** The permanent kernel mapping registers the local APIC
page using the physical address validated by architecture startup. Virtio
drivers register configured MSI-X routes while their entries are masked.
Each subsequent vector-control write publishes the mask state together with
the driver transition, including transient IRQ service masking and reset.
The report samples each route separately. A retired device's permanent route
continues to show its programmed mask. Unreported hardware remains outside
the partial inventory contract.

## Delivery and qualification

The visual references establish three tabs, 60-second histories, the process
table and the disk selector. Resource Monitor uses application and hardware
icons, shaded plots with numeric scales, and color-coded disk summaries.
The graphical Terminal advertises its Braille drawing cells in the child
environment. `fetch` uses color and Braille cells to draw the mountain and
wordmark directly from its visual reference. Short windows keep the compact
artwork in view and earlier summary lines in scrollback as needed. ANSI
consoles without those cells use ASCII art. Redirected output is plain.
[Overview](../gui_mockups/Gultall%20Resource%20Monitor%20Overview-1.png) · [Processes](../gui_mockups/Gultall%20Resource%20Monitor%20at%20Sunset-2.png) · [Disk I/O](../gui_mockups/Gultall%20OS%20Disk%20I_O%20Monitor-3.png) · [`fetch`](../gui_mockups/Gultall%20Terminal%20Fetch%20on%20Desktop.png)

Build `/bin/fetch` as a normal command with the generated ELF definition and
manual. Print a compact line-oriented summary using stdout and honor terminal
redirection. A failed source affects its own field, and a successful write of
the summary succeeds even with unavailable fields. A write failure returns a
failing exit status. Build `/bin/resource-monitor` as an ordinary desktop client
with a shipped Programs and search descriptor. Use existing compositor lifecycle,
text and scrolling facilities. Add a **Disk I/O** view with read and write
throughput and operations per second for each online disk. Refresh about once
per second, process bounded report chunks between event dispatches, and distinguish pending or failed refreshes from
valid zero values. Allocate row storage fallibly and independently of the number
of visible rows. Stay responsive and identify incomplete data if storage runs
out. A later successful refresh replaces the earlier view. Update the version
source to `Milestone 38a` and verify the built splash. [Command metadata](../payloads/commands/definitions) · [Launcher descriptors](../config/launcher) · [Desktop client](../payloads/desktop_client.rs)

- Exercise the report ABI through native payloads. Cover short and boundary-
  spanning reads, invalid buffers, cancellation, cursor progress after exit,
  concurrent publication and retirement, process visibility across a
  delegated identity, and hardware-map denial for an ordinary account. Check
  reserved and untouched demand pages, committed and touched demand pages,
  multithreaded ownership, shared mapping, release, failed
  allocation and return to baseline. Document report formats, visibility and
  the existing file ABI used by the consumers.
- Build a normal release and boot an installed guest as an ordinary user. Run the
  same hashed `fetch` executable with two different configured vCPU counts and RAM
  sizes. Compare the counts to the kernel online inventory and configured vCPUs.
  Reconcile managed bytes with boot usable memory plus loader reclaim. Independently
  compare against the configured RAM and account for reserved ranges. Re-run
  `fetch` later in the same boot and verify uptime advances. Exercise invalid
  release metadata and unavailable CPU brand without fabricated values.
- Launch Resource Monitor from Programs and search. Observe a real guest workload
  appear, use CPU, commit and touch memory, block, resume, free memory and exit.
  Compare an idle baseline, a sustained single-thread load and a concurrent load
  spread over multiple CPUs. Check system and process metrics, scrolling, input,
  close and desktop responsiveness. Run focused VM and scheduler regression tests
  and measure accounting overhead on a scheduler-heavy workload.
- Terminate an authorized hung application and observe its normal retirement
  while another application stays usable. Verify denial for an ordinary user
  targeting another user's process, protection for critical processes, and
  safe failure if the selected process exits before the action commits.
- Read the platform reports on QEMU and the ThinkPad and reconcile them with
  the owning subsystems. Exercise a missing feature and actual enabled state.
  Verify that uptime advances across opens and ordinary users can
  read hardware reports in chunks without granting device access.
- On an installed guest, compare direct `/sys` reads and the Disk I/O view
  before, during, and after controlled storage activity. Use a disposable disk
  and a long enough workload to cover multiple refreshes. Check nonzero read
  and write rates during sustained activity and valid zero samples when idle.
  Verify partition I/O is counted once, successful and failed requests affect
  the success counters as documented, and capacity agrees with device geometry.
  Validate NVMe and virtio-blk with focused native probes.
- Run the CPU and memory comparison on the designated ThinkPad. Record the
  logical CPUs Gultall actually brought online, correlate the APIC inventory
  with the captured hardware topology, and record per-CPU sample evidence from
  an opt-in qualification probe under idle and distributed load. Verify that a
  single busy logical CPU contributes approximately one CPU's share. Record the
  memory-map reconciliation. Keep physical evidence pending if the device is
  unavailable. Record the actual QEMU accelerator separately. [Hardware inputs](THINKPAD-HARDWARE.md#m38a-m46a-and-m56a-cpu-and-memory) · [Build and qualification](../README.md#build-and-run)

PAYLOAD-001's SDK consistency checks apply if the existing file ABI changes.
VM-003 remains open and nonblocking.
The M37a review's FS-009 and QUAL-005/006 triggers concern separate filesystem and
fixture changes. This milestone uses the existing desktop surface path and does
not change the QUAL-012 disposition. [Debt register](../qualification/debt) · [Predecessor review](../MILESTONE_REVIEW.md)
