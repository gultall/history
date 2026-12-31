# M1 framebuffer console and physical boot

M1 adds firmware framebuffer output using the existing Limine/UEFI boot path.
It requires no firmware runtime calls, native GPU driver or graphics service.
QEMU behavior is demonstrated. The founder reported a black built-in display on
the first ThinkPad P16 Gen 2 attempt; successful physical boot is **not qualified**.
Subsequent retests exposed a BOOT 4 arithmetic overflow, then BOOT 7 rejecting
reserved ACPI storage. Both defects are corrected; full physical boot remains
unqualified pending another retest.
This document records implementation choices within the accepted foundational
contracts; it does not amend milestone criteria or declare acceptance.

## Boot, memory and ownership

`boot.rs` requests the revision-zero framebuffer response from the pinned Limine
protocol. `framebuffer::discover` copies the selected descriptor into kernel-owned
state before replacing loader mappings. It selects the first supported display;
it discovers address, width, height, byte pitch, bits per pixel, memory model and
RGB channel sizes/shifts. EDID and mode enumeration are not needed for this console.
It accepts packed RGB with 16, 24 or 32 bits per pixel and nonoverlapping 1–8-bit
channels. Indexed, bit-packed and other formats are rejected explicitly.

The pure `gultall_core::framebuffer::Layout` validates dimensions, complete cells,
pitch, channel masks and all size arithmetic. Layout fields are private to preserve
validation. The physical address is recovered from the loader HHDM address. The
entire page envelope must lie inside framebuffer reservations (Limine memory type
7), inside the existing 64 TiB direct-map envelope. A framebuffer cannot overlap
allocator-owned RAM or acquire an ordinary write-back RAM alias.

`memory::kernel_map` creates permanent supervisor RW/NX framebuffer pages in the
existing direct-map region, before any process roots copy shared upper entries.
PCD|PWT selects PAT entry 3. Each processor validates PAT support and that this
entry is UC before using the kernel root. Unsupported cache state fails boot
rather than accessing device memory with an unknown memory type. The console
starts through Limine's retained framebuffer mapping before RAM initialization.
The existing HHDM==DIRECT check runs before activating the kernel root, so the
same virtual aperture is retained across handoff. SFENCE drains initial WC output;
boot adoption clears PGE to flush any loader global translations before switching
to the permanent UC mapping. APs do the flush before their assembly stack/root
pivot; they never return on an unmapped loader stack. Ordinary process switches
retain the existing CR3 protocol. Firmware/loader storage stays retained under
BOOT-001. Naturally aligned 16/32-bit pixels use packed volatile stores; 24-bit or
unaligned layouts use byte stores. No native GPU or firmware runtime calls are used.

The framebuffer device is a permanent borrowed aperture, never an allocator Frame.
Boot page-table allocation is fallible and uses the existing fatal boot-allocation
policy before publication. Text rendering allocates nothing, so ordinary output
introduces no resource-exhaustion path or shadow-buffer capacity limit. An absent,
malformed or unsupported framebuffer leaves serial working and emits an explicit
fallback diagnostic; that boot does **not** satisfy M1's display requirement.

## Console and concurrency

`console.rs` mirrors kernel diagnostics and syscall output to serial and framebuffer.
The syscall remains native ABI number 0: RDI user address, RSI byte length, RAX bytes
accepted; at most 256 bytes per call, invalid buffers return -14, unknown calls
return -38. User range/permissions checking and copying precede either device lock.
The return value counts bytes accepted by at least one sink. If a framebuffer is
available it accepts all copied bytes even if COM1 times out; with serial alone,
the previous bounded partial-write behavior remains. No raw user pointers reach
the renderer. No new syscall, special payload path or userspace authority grant
is necessary. Both sinks remain supervisor-only.

Serial formatting preserves its existing whole-record IRQ-safe device lock.
Framebuffer serialization protects its cursor, pending scroll/line clear, and at most
one glyph or cell-sized copying/clearing step. High-resolution scrolling and clearing release the
lock between cells; tabs insert four separately rendered spaces. IRQ exclusion prevents diagnostic
reentry on the same CPU, acquire/release locking handles SMP, and guards restore
the previous interrupt state. Device locks never nest and no allocator or scheduler
lock is held while writing. Independent work continues on other CPUs. Output
from simultaneous callers may interleave on the framebuffer, and sink order may
differ; there is no cross-device transaction guarantee. Framebuffer output is
attempted before serial polling. COM1 is enabled only after a 16550 scratch-register
probe; absent UARTs do not incur repeated device polling. Panic reporting first
tries the framebuffer lock without waiting, then uses the existing lock-independent
serial emergency path. If the framebuffer lock is held, fatal output skips that
sink rather than deadlocking. Fatal framebuffer formatting holds its acquired lock
until reporting finishes; normal output remains cell-bounded.

The original ASCII font uses 5×7 glyphs enlarged to 10×14 pixels in 12×16 cells.
White text appears on black. CR resets the column, LF advances a row, tab inserts
four spaces, and unsupported bytes display `?`; there is no UTF-8/ANSI parser.
The display scrolls upward by one text row at the bottom, clearing the last row
for new output. Copies proceed top-down in cell-sized steps, preserving pitch
padding and any partial row below the text area. The device copies bounded
scanline spans with aligned x86 REP MOVSQ device accesses and volatile byte
fallback/tails, avoiding per-byte device accesses in the common aligned mode
without widening lock scope. The first line is cleared lazily too: startup does
not clear the entire panel before printing. Untouched rows can retain loader content
until used by the console. Scrolling allocates no shadow screen and releases the
lock between steps to bound IRQ exclusion. Boot summaries scroll off the display
after enough output; serial retains the full log. Screen dimensions
and usable text population derive from the supplied mode. No fixed screen array,
mode assumptions, allocation ceilings or process limits were added.

## Reproduce the QEMU demonstration

Build prerequisites and pins are unchanged from README.md. Run:

```sh
python3 tools/gultall.py build --fixture
python3 tools/demo_m1.py --cpus 4 --ram 128 --output build/m1-standard
python3 tools/demo_m1.py --cpus 2 --ram 512 --vga virtio --width 1024 --height 768 --output build/m1-virtio
```

The helper boots the GPT qualification image, waits for CPU and A/B/C serial progress,
stops the guest through QMP over stdio and requests an actual display screendump.
It records serial output, command and artifact hashes. Inspect `framebuffer.ppm`
for visible RAM, CPU count and A/B/C; the helper's serial assertions alone do not
prove framebuffer content. Requested EDID geometry is test configuration, not a
kernel mode requirement; the kernel reports the mode it actually receives.
For a second actual geometry, place `resolution: 1024x768x32` inside the
`/Gultall` entry of a copy of `build/limine.conf`, then copy that test configuration
into the disposable GPT image using mcopy with its EFI partition offset.
Use the current fixture configuration as the base to preserve its GPT selectors.
The archived `qualification/evidence/m1/virtio-1024-limine.conf` is the exact tested
configuration. Rebuild normally afterwards to restore the default boot image.
`just run` continues to show the graphical display with serial in the terminal.
The helper never constructs missing guest pixels or edits guest output.

Focused M0 regressions used for this change are 1 CPU/128 MiB (involuntary
preemption and actual memory exhaustion) and 4 CPUs/512 MiB (parallel execution,
migration and interrupt stress). Each runs the existing full guest assertion set.
After qualification, rebuild the fixture before running the interactive demo.
The production image has a separate path.

## Black-screen diagnosis and early-panic regression

The first reported physical attempt showed brief possible bootloader text followed
by a black built-in panel for more than ten seconds. This does not establish that
the kernel reached entry or identify a root cause. Before the diagnostic update,
RAM setup, page-table construction, and a full UC byte-store framebuffer clear
all preceded the first visible kernel text; panic reporting was serial-only.
These paths could hide both slow initialization and an early fatal error.

The M1 `just flash` image built a five-second verbose menu headed **Gultall hardware boot**,
using the [documented Limine v9 configuration](https://raw.githubusercontent.com/limine-bootloader/limine/v9.x/CONFIG.md).
It fixes paging to the accepted four-level contract. Normal QEMU builds retain
instant boot. The guest emits BOOT 1 at framebuffer entry, BOOT 2 before CPU
inventory validation, BOOT 3 before physical RAM setup, BOOT 4 before kernel table
construction, BOOT 5 before changing roots, BOOT 6 after the switch, BOOT 7 before
ACPI validation, BOOT 8 before CPU resource setup and BOOT 9 before AP startup.
Report the last visible stage and any FATAL text when retesting. If the loader menu
appears but BOOT 1 does not, entry/response adoption/display selection is still
unresolved. This update is a diagnostic and latency correction, not a claim that
the reported physical failure has been reproduced or fixed.

The explicit `boot-panic-test` feature raises an intentional panic after BOOT 2,
before the allocator starts, then leaves QEMU halted for display inspection.
Normal builds and `just flash` never select this feature. To reproduce its test:

```sh
python3 tools/gultall.py build --fixture
cargo build --release --target x86_64-unknown-none -p gultall-kernel --features boot-panic-test
llvm-objcopy --strip-debug target/x86_64-unknown-none/release/gultall build/panic.elf
mcopy -o -i build/gultall-fixture.img@@1048576 build/panic.elf ::/gultall
python3 tools/demo_m1.py --expect-early-panic --output build/m1-boot-panic
python3 tools/gultall.py build --fixture
```

The test helper requires the specific intentional FATAL and absence of BOOT 3;
inspect the captured display for the actual message. `just lint` includes this
feature. Rebuild normally afterwards to restore the ordinary guest image.

## High physical kernel placement correction

The founder's next physical retest displayed BOOT 4 and
`kernel/src/memory.rs:287:23: attempt to add with overflow`. This confirms early
framebuffer output and narrows the failure to kernel-image address translation.
The old expression `physical_base + virtual_address - virtual_base` adds first;
with the high-half link address `0xffffffff80000000`, a valid high physical placement
can overflow that intermediate sum. Disabling overflow checks would hide the bug.

`gultall_core::image_physical` now checks the virtual offset before adding it to the
physical base, and validates the result against the existing physical envelope.
Invalid offsets and overflow return errors through the existing boot failure path.
The direct-map text/rodata write-protection check now compares physical addresses
against the checked protected image interval instead of wrapping virtual arithmetic.
Mapping flags, ownership and publication rules are unchanged. BOOT 4 also logs
`KERNEL_IMAGE` with actual physical/virtual bases for future diagnostics.

The host regression covers bases below/at/above 2 GiB, above 4 GiB, near the direct
map boundary, invalid offsets, addition overflow and unsupported physical results.
The actual high-placement QEMU case is 4 CPUs/2560 MiB on the pinned q35 platform:
the normal guest loaded its kernel at `0x998cb000` (above 2 GiB), passed BOOT 4 and
ran A/B/C. This case also runs the existing full guest qualification assertions:

```sh
python3 tools/gultall.py qualify --single --cpus 4 --ram 2560
python3 tools/gultall.py build --fixture
python3 tools/demo_m1.py --cpus 4 --ram 2560 --output build/m1-kernel-over-2g
```

Check the actual `KERNEL_IMAGE` address when reproducing; simply requesting more
RAM does not guarantee high kernel placement. QEMU's ordinary 3 GiB configuration
still placed the image below 2 GiB in this environment. The 1 CPU/128 MiB focused
regression remains the ordinary low-memory/exhaustion control. These tests verify
the arithmetic correction on QEMU; successful full ThinkPad boot remains unverified.

## ACPI tables in generic reserved memory

The next founder retest passed BOOT 4 and reached BOOT 7, failing the old
`ACPI table outside retained firmware RAM` assertion. The supplied Linux captures
show RSDP `0x4d2fe014` and XSDT `0x4d2fc188` in the ACPI table region, while FADT
`0x4f961000` and MADT `0x4f95f000` lie in generic reserved memory
`0x4d2ff000..0x4fcff000` (end exclusive). The old reader accepted only Limine types
2/3/5, and the initial kernel root did not map generic reserved memory above the
legacy window. Accepting the address without creating its mapping would not fix
this failure. The exact original failing table was not logged; the dump establishes
a valid placement the implementation must support.

`memory::firmware_bytes` now validates coverage across adjacent retained ranges
(types 1/2/3/5), checking arithmetic and the existing physical-address envelope.
It rejects usable allocator RAM, gaps, bad memory, image/module storage, framebuffer
ranges and unknown types. For a missing leaf it validates the full page envelope,
then maps only those referenced pages: supervisor RO/NX, UC for generic reserved
storage, WB for other retained firmware RAM. Existing physical aliases/cache types
are checked and preserved. No entire reserved PCI/MMIO aperture is mapped as RAM.
Checksums, lengths, MADT record bounds and CPU-inventory reconciliation remain
mandatory; firmware table bytes must remain immutable and retained.

This mapping API is BSP-boot-only: it rejects calls after CPU inventory publication,
which precedes AP release and process-root creation. It uses the existing table
builder, volatile PTE accesses and local INVLPG after new leaves. No other CPU uses
ROOT during mutation; no global execution lock or runtime shootdown claim is added.
Firmware pages are borrowed permanently and never become allocator Frames. Table
allocation failure returns an error; linked partial tables remain ROOT-owned and
the caller fails boot with the requested range and error visible. BOOT-001 remains
open; future loader-memory reclamation must preserve referenced firmware storage.

The shared pure ACPI validator is tested against the supplied 476-byte MADT. Its
checksum is valid and it describes 28 enabled xAPIC IDs (including noncontiguous
IDs), with four disabled entries. Tests also cover the captured physical ranges,
adjacent descriptors, gaps, disallowed memory types, overflow, truncated/corrupt
records and duplicate CPU IDs. Only the MADT and relevant address metadata are
stored in `core/tests/fixtures`; hashes identify the original supplied captures.
A host inspection checked all 44 captured standard table lengths/checksums; FACS,
which has a different layout, is excluded from that standard-table check.

The qualification-only guest fixture omits its real reclaimable RSDP page from
the initial root and presents that retained region as generic reserved to the
reader. It changes neither loader records nor allocator ownership. The guest
then exercises the real mapping path, checks signature/checksum, actual supervisor
RO/NX/UC PTE bits, mapping reuse and rejection of allocator RAM. Normal builds have
no omission or classification override. The existing constructor-failure and
exhaustion tests exercise the common page-table builder's allocation failures.
Focused 1 CPU/128 MiB and 4 CPU/2560 MiB guest suites pass with this additional
`firmware-mapping` assertion. This validates the mechanism on QEMU, not full
physical ThinkPad operation; another physical boot is still required.

## ThinkPad P16 Gen 2 qualification procedure

Physical testing is mandatory for M1 acceptance. No physical target is attached to
this workspace. The first founder-run attempt failed to produce console output;
its exact inventory/firmware settings have not been supplied.
Record CPU model/topology, installed RAM, GPU/display configuration, firmware
version, Secure Boot configuration and boot medium when testing. Follow the
foundational requirement for founder-approved firmware setup; this image is unsigned.
Do not infer built-in keyboard, trackpad, storage or networking support from boot.

1. Build the normal image with `just build` and record the image/kernel SHA-256.
2. Use `just flash /dev/sdX` on the Linux development host, identifying the
   expendable whole USB disk explicitly and unmounting its partitions first. This
   rebuilds normal Gultall and requires device-specific destructive confirmation.
   It writes and verifies an MBR EFI System Partition containing
   `EFI/BOOT/BOOTX64.EFI`, root `limine.conf`, and root `gultall`. See README.md for
   prerequisites, safeguards and the unsigned-boot requirement. Plain build/run
   tooling still writes only synthetic images.
3. Boot that medium in UEFI mode on the designated ThinkPad. Do not modify its
   internal storage. Photograph the display early enough to include FRAMEBUFFER,
   MEMORY, CPU_INVENTORY, CPUS discovered/online, and continuing A/B/C output.
4. Verify dimensions/stride/format are discovered for that machine, reported online
   count matches discovered supported CPUs, usable RAM is plausible for the actual
   loader reservations, all three userspace labels progress, and no fatal exception
   appears. Record several seconds of progress, not merely a static firmware screen.
5. Preserve photos/observations and serial output if a COM1 diagnostic connection
   actually exists. A missing physical COM1 device does not prevent framebuffer
   output. Report failures and unsupported hardware explicitly.

QEMU is not a substitute for these steps. Until a successful physical retest is recorded,
M1 retains an unsatisfied mandatory acceptance criterion.

## Debt

BOOT-001 (loader memory retention, due before M5) and VM-001 (bounded interrupt
retirement, due at M3 arbitrary mappings) remain accepted open deferrals. Neither
blocking condition is reached here, and neither is declared closed. No new blocking
debt is knowingly deferred. Circular output, ASCII coverage, UC performance and
best-effort emergency panic reporting are explicit limits of the minimal console;
M2 can use the same validated aperture without implementing a compositor.

## M14 high-resolution console shadow

The physical M14 shell exposed slow visible scrolling at 3840x2400. M14 adds an
optional write-through RAM shadow funded before AP startup using the existing
segmented allocator. The borrowed device aperture remains UC, without a PAT or
mapping-policy change. Scroll reads RAM and skips unchanged device spans; all
writers share the existing output lock and shadow. Allocation failure rolls back
and diagnoses the direct-renderer fallback. Prior pixels are snapshotted once so
startup diagnostics/artwork remain intact. See [M14 contracts](M14-IMPLEMENTATION.md#physical-high-resolution-scrolling-correction)
for lifetime, memory cost, synchronization and actual test evidence. Physical
responsiveness qualification remains pending until the corrected candidate runs.


The subsequent M14 physical R4 retry was better but remained slow. The current
M14 correction preserves Limine's protocol-defined PAT5 WC framebuffer type when
building the permanent root; PAT0 RAM remains WB and PAT3 other MMIO remains UC.
Every CPU validates these entries before adopting that root. No PAT/MTRR state
is reprogrammed, no WB framebuffer alias exists, and the existing boot-root
WC-store drain/TLB flush is retained. Each framebuffer-lock guard now SFENCEs
before unlock, preserving cross-CPU device/shadow ordering. A private radix index
bounds shadow-page lookup independent of cursor distance. These current contracts
supersede the earlier M1/R4 permanent-UC description above; see M14 evidence for
hardware qualification status. Framebuffer WC stores alone are not an atomic
presentation/vsync protocol, which remains outside this text-console stage.
