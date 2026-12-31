# M14 — ThinkPad interactive shell and clock

M32a adds in-place recovery for i8042 keyboard capture loss.
[Current recovery and qualification](../qualification/debt/KEYBOARD-002.md)

Implementation branch `milestone_14_dev` starts at accepted M13c
`ccb4f32186f6736eecbc6809cec45bd18b5bf5c1`. Physical acceptance remains pending.
The target and founder-approved scope are in milestones/ and
[hardware evidence](THINKPAD-HARDWARE.md#m14-shell-clock-and-boot).

## Keyboard and interrupts

FADT's 8042-present boot flag normally authorizes ports 0x60/0x64. The first
physical R2 boot exposed an actual firmware contradiction: captured FADT revision
6, OEM `LENOVO`, table `TP-N3T  `, OEM revision `0x1550` (N3TET55W 1.55), length
276 sets only the legacy-devices bit, while its DSDT KBD device declares _CID
PNP0303 and static _CRS ports 0x60/0x64, IRQ1. A narrowly matched firmware quirk
permits discovery for exactly that table identity/flags; unknown absent-bit
firmware remains unsupported. Controller interface/ACK initialization still must
succeed. A captured FADT fixture tests this fallback and rejects altered firmware
identities. This is explicit firmware compatibility policy, not a generic AML
interpreter or a byte-pattern discovery claim. Future firmware requires evidence
or namespace discovery rather than broadening the match without validation.
The already validated MADT supplies IOAPIC resources and ISA IRQ1 overrides.
Discovery validates the selected aperture, GSI range, polarity/trigger encodings
and indirect-register extent, then masks the route. Vector 66 belongs to i8042;
virtio allocations start at 67. PICs remain masked. IOAPIC selector/data accesses
serialize under the route lock; IRQ destination is the existing CPU0 xAPIC ID.
This is one physical controller, not a keyboard population ceiling.

BSP initialization disables both ports, drains bounded stale data, reads config,
sets ignore-keylock, disables translation and IRQs, and tests the keyboard port.
It enables the port and waits for the keyboard to acknowledge F5 (restore
defaults and disable scanning). The driver uses the default scan set 2.
On the translated keyboard path Linux's atkbd also skips explicit scan-set
selection. The ThinkPad intermittently times out waiting for the parameter
ACK in that F0 02 exchange. Activation enables controller translation before
issuing F4 and requires its ACK before publishing the worker and unmasking
the route. This policy applies to Gultall's supported translated keyboards.
[Linux atkbd](https://github.com/torvalds/linux/blob/v6.12/drivers/input/keyboard/atkbd.c#L823-L841) · [KEYBOARD-005](../qualification/debt/KEYBOARD-005.md)
Command writes/replies have bounded waits, ACK checks and up to three RESEND
attempts. Stale boot scan bytes are ignored while awaiting keyboard ACKs, with
a bound on total polling. Controller configuration is written while scanning
is disabled; enabling scanning is the final command, and capture is primed after
route unmask so an earlier masked edge cannot strand a byte. No controller/keyboard self-reset is imposed on laptop firmware.
AUX remains disabled until M20; even AUX-tagged error bytes never enter keyboard
state. Runtime LED commands are serialized by the same permanent worker;
only IRQ capture reads the data port after activation. Translation
produces set-1 wire bytes; the pure core decoder maps them to existing EV_KEY
codes, including E0 arrows/right modifiers, Print Screen fake-shift filtering,
and momentary Pause. Userspace retains US ASCII, lock, character and line policy.
Typematic makes become value 2; real releases become value 0.

Activation funds Source, Device, namespace membership and worker before enabling
scanning/IRQs and unmasking the route. Source/device/task allocation failure
releases private owners; namespace/start failures discard the unpublished worker
and remove registration with the route masked. Successful publication pins one
permanent controller worker/source until reboot. It registers the ordinary
`/devices/keyboard-i8042` node, discovered by unchanged init capability enumeration
and bound through the existing default seat. Shell/echo get existing explicit
consumption grants. No kernel text translation or demonstration-only reader exists.

The IRQ drains at most 64 bytes into a pre-funded 64-byte capture FIFO and wakes
one worker. This bounded transport policy limits IRQ latency/storage, not readers,
files or sources. Capture lock protects FIFO/failure/task publication; no memory
allocation, user copy or subscription traversal occurs in IRQ. Worker decoding
and Source::report run preemptibly. Existing parking/wakeup arbitration prevents
empty-check races. Error/overflow masks the route, retires the source, detaches
seat state, wakes readers, unregisters the node and parks the permanent worker.
No fabricated all-up state is passed off as recovered hardware state. Recovery
requires reboot; physical hotplug and AUX/TrackPoint commands belong to M20.
Silent upstream loss remains an observed-state limitation as with virtio.

## Shared monotonic clock

ACPI PM is preferred to HPET when its FADT resource is usable. Its one platform
counter supplies a shared epoch without comparing independent CPU counters.
The backend supports system-I/O GAS/legacy ports, 24/32-bit widths and the ACPI
3,579,545 Hz rate. Unsupported GAS spaces/widths and out-of-range addresses are
rejected; a nonzero extended GAS takes precedence. Registration checks progress.
Three ordered reads mitigate non-atomic chipset samples, with bounded retries.
Only the counter/extension state is serialized under a short IRQ-safe lock;
unrelated kernel work is not serialized. Conversion uses checked wide arithmetic.

`Counter` extends modulo ticks from a boot sample. Sampling must occur more often
than half a counter period: 2.34 seconds for 24 bits (approximately 600 seconds
for 32 bits). The existing ~10ms periodic local APIC interrupts sample it on all
online CPUs, including idle CPUs; BSP startup-wait polling covers AP bring-up.
Current S0 HLT idle is supported; suspend and arbitrary debugger/firmware stalls
longer than this bound are not. Those require a persistent reference/reseeding
protocol before power management is extended. A detected backwards/overlarge
extension failure permanently latches source failure; no backend switch changes
the established wall/deadline epoch. Under the M40d BOOT-004 correction,
exhausted triple-read retries return a transient error for that call without
permanently latching source failure. Multiple unobserved complete wraps cannot
be detected from this hardware alone. This is an explicit maintenance invariant.

HPET remains a fallback when PM registration is unsupported; TSC remains CPU-local
and is never advertised as shared merely because rate calibration succeeds.
Physical validation must qualify the selected source, not infer reliability from
Linux. Existing RTC anchoring and America/Denver conversion consume the new
shared elapsed clock unchanged. No syscall/descriptor/right/error/layout changes
occur: calls 29/37/38–44 and both C/Rust libraries were checked against
SYSCALLS.md. Its backend/clock-selection notes are updated; no wrapper edits are
needed for these implementation-only backends.

References: [ACPI fixed hardware timer](https://uefi.org/specs/ACPI/6.5/04_ACPI_Hardware_Specification.html),
[FADT](https://uefi.org/specs/ACPI/6.5/05_ACPI_Software_Programming_Model.html#fixed-acpi-description-table-fadt),
and primary [Linux controller definitions](https://github.com/torvalds/linux/blob/master/include/linux/i8042.h)
were consulted for register semantics; no external driver code was incorporated.

## Builds and qualification

`config/version.jsonc` labels this image Milestone 14 through the existing shared
packaging/early-splash handoff. `just qualify-m14` tests real QEMU i8042 IRQ input,
init/seat/shell, file operations, environments/PATH, errors, framebuffer pixels,
respawn, shared time over counter wraps and deadlines without HPET. The mixed
profile routes PS/2 and virtio to separate consoles and checks both plus aggregate
Shift. Historical automated profiles explicitly omit the unused PS/2 controller;
normal `just run` enables it alongside virtio. Pure tests cover capture exhaustion,
AUX/error isolation, decoder transitions, PM resources and wrap/backwards handling.

`just prepare-m14-hardware` creates shell/echo/intentional-failure USB artifacts
and hashes without touching a disk. `just qualify-m14-usb` boots those exact files
in QEMU. The optional `/tests/clock_probe` uses existing public calls from a
migratable native process; it cannot fake time or hardware support. It is omitted
from a default build. [Physical instructions](M14-HARDWARE-TEST.md) define the
mandatory remaining validation, including rate and UTC/local-time comparison.

No recorded debt is closed by this implementation. ALLOC-002/HANDLE-001 remain
due before M17, FS-002 before M23, ENV-001/002/003 before M27, API-001 before M47b.
This adds one bounded input transport and one shared timer, not populations that
activate their earlier workload-pressure triggers. M17 raw-input enforcement and
revocation remain deferred as previously approved. Exact executed results and
unverified physical criteria belong in the handoff and retained evidence.

## Physical high-resolution scrolling correction

R3's physical retry confirmed working keyboard input. The founder then reported
that reaching the display bottom made all lines flash before new output appeared.
The existing UC renderer read/copied a full framebuffer on every scroll; at the
actual 3840x2400/15360-byte stride this is 36,864,000 bytes of device transactions.
This observation requires a responsiveness correction, not a claim of lost input.

The console now optionally owns a write-through RAM shadow through the existing
Surface boundary. After kernel-root adoption and before CPU/clock publication,
BSP funds a complete Segmented buffer using the existing fallible frame allocator,
then snapshots prior artwork/diagnostics once in bounded page intervals. R4 initially used owned
mutable cursors in that chain. After the founder reported improvement but still
slow line-by-line scrolling, the current implementation adds a private radix
index over those same pinned segments. Lookup is bounded by machine address
width (at most six 512-way levels), including jumps from screen bottom to top.
Index pages are fallible metadata, not a new allocator or population ceiling. The shadow consumes framebuffer byte length plus
per-segment headers (about 36.9MB plus headers on this panel); capacity follows the
actual hardware, not a fixed resolution ceiling. Partial construction releases
all private frames; failure diagnoses and retains the original direct renderer.
No allocation occurs during rendering, scrolling, clear or emergency output.

The same output lock owns device pixels, shadow and cursor state. All normal,
splash, clear and emergency writes go through the buffered surface. Scroll source
reads come from RAM. Equal scanline spans generate no device writes; changed spans
use bounded packed stores. Copy order, padding, cursor, artwork reservation and
SMP interleaving semantics stay unchanged. The permanent aperture now preserves the boot protocol
WC mapping (PAT5); other MMIO remains UC (PAT3), and RAM remains WB (PAT0). Every
CPU validates all three protocol-provided types before adopting the kernel root.
No PAT/MTRR reprogramming or WB device alias is introduced. SFENCE runs before
every output-lock release, including emergency paths, so older buffered stores
cannot overwrite a newer CPU's pixels after the RAM mirror has advanced. Existing
boot-root SFENCE/global-TLB flushing remains in place. See the primary
[Limine caching contract](https://github.com/limine-bootloader/limine-protocol/blob/trunk/PROTOCOL.md#caching). Initial snapshot is the
only new full-device read, during BSP boot before shared-clock initialization.
Future display ownership handoff must withdraw/invalidate this mirror before any
other process/driver writes the aperture; no independent writers are permitted.

Core tests compare exact pixels/padding for 16/24/32-bit formats, reject any device
read in shadow scrolling, prove zero writes for identical empty rows, and exercise
the exact 3840x2400 boundary. Qualification checks real segmented-page crossings,
reverse access and every partial four-page allocation failure with exact rollback.
The actual native guest scroll test uses the standard 3840x2160 GOP mode (the pinned
OVMF does not expose 3840x2400), validates all retained glyphs and subsequent shell
output. Physical R4 must still confirm acceptable scrolling on the actual panel.

## Approved LED-output extension (2026-11-16)

The founder approved [M14-LED-PROPOSAL.md](M14-LED-PROPOSAL.md). Seat control
rights now include OUTPUT=16 (mask 27); subscription rights include OUTPUT=16
(mask 28). SUBSCRIBE checks both SUBSCRIBE and OUTPUT when output is requested;
startup grants preserve equal/reduced rights and require DELEGATE. Init requests
control 27, accepts default-seat service rights exactly 4 or 20 and grants the
normal shell 20. Retained parent subscriptions add DELEGATE. Echo still receives
4 and its behavior is unchanged. No existing consume-only capability gains
output authority. All type/descriptor layouts remain unchanged. The living
syscall reference and C/Rust wrappers document the immediate SET_LEDS operation.

`Source` has an optional boot-lifetime, nonblocking LED callback. Submission holds
source connection serialization. Seat output holds management serialization and
checks terminal state, then submits one source at a time without holding the
core lock. Lock order remains management -> source -> driver capture; IRQ and
worker never acquire management/source locks while holding capture. Unsupported
and disconnected bindings are skipped; backend failure returns the already
accepted count, or errno if none accepted. No atomic multi-source guarantee is
claimed. There is no allocation or retained caller pointer per update.

The existing i8042 worker and CAPTURE lock serialize coalescing desired state,
ED/ACK/native-mask/ACK and scan dispatch. Native Num/Caps bits map to PS/2 bits
1/2, with Scroll Lock off. The pure `ps2_leds` state machine preserves E0/E1
prefixes across command replies. Each attempt has a 500ms deadline, serviced by
ordinary APIC timer wakes; the worker tests controller availability once per
service and never spins. A byte permits three sends after explicit RESEND;
ambiguous timeout, exhausted retries or command errors disable output until
reboot and diagnose failure. Late ACK/RESEND bytes are filtered. Existing
capture loss/parity/overrun remains terminal for input. Worker wake and park
registration use CAPTURE and the existing WakeBatch protocol. No PAT, clock,
syscall-number, key-event or queue-layout changes are introduced.

The shell requests indicators after initial SYNC, after fresh userspace lock
changes and after loss recovery. Repeats never toggle policy; a respawn resets
policy and indicators. Output failure is diagnosed once and leaves input usable.
Virtio output remains unsupported. Conflicting authorized writers use latest
accepted desired state; there is no authoritative kernel lock-state query or
automatic replay on bind. M17 must revoke OUTPUT with its associated seat/raw
input domain and check in-flight output/grant races before protected startup.

`input-led-tests` is a read-only serial trace of fully ACKed native masks in the
same worker. `GULTALL_LED_TESTS=1` enables it for `just qualify-m14-leds`; it changes
neither command bytes/replies nor input and is omitted from physical candidates.
The test uses actual QEMU keyboard events, verifies repeated makes, rapid toggles,
Caps/Num combinations, cross-source policy and fresh-shell reset. Unit tests
inject transport faults/RESEND and interleaving into the same pure state machine;
those are mechanism tests, not physical fault qualification. The PS/2 transport
encoding is cross-checked against [QEMU's keyboard implementation](https://github.com/qemu/qemu/blob/master/hw/input/ps2.c).

## Boot-time framebuffer mode inventory

At the founder's request, the framebuffer request now asks for Limine response
revision 1, using the paired vendored v9 header. The existing 64-byte revision-zero
framebuffer prefix remains the display-adoption interface. A separate V1 adapter
reads `mode_count`/`modes` only when the response revision is at least 1; compile-time
size/offset checks match the vendored C layout. Older responses retain normal
console behavior and diagnose the unavailable inventory. Absent/null arrays,
null entries and pointer-count overflow are diagnosed without imposing a fixed
mode/display population limit.

The BSP prints `FRAMEBUFFER inventory`, per-display `FRAMEBUFFER modes` headers
and one `FRAMEBUFFER mode` line per supplied mode after RAM shadow/device setup
and before AP startup or `finish_handoff`. Lines include active dimensions,
mode index, width/height/bpp, pitch, memory model and RGB size/shift fields. Output
uses the ordinary mirrored boot console and samples the PM counter between mode
lines while AP timer sampling is not yet running. The traversal allocates nothing, retains
no loader pointers and completes before loader memory reclamation. It neither
selects a new mode nor certifies that firmware SetMode will succeed. This is
Limine's firmware inventory, not a list of native GPU-driver modes.

No userspace syscall, rights, descriptor or wrapper contract changes; the living
reference and both libraries remain consistent without edits for this diagnostic.
The development version remains Milestone 14. `qualify_m14.py` now checks that
QEMU supplies a complete, sequential inventory containing each display's current
mode, alongside its existing physical-input, shell, clock and splash checks.
