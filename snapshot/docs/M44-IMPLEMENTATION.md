# M44 runtime power and recovery

M44 uses published master `80ab1bc4` as its base. The image identifies itself
as Milestone 44 and reports kernel release `0.44.0`.

## Runtime ownership and limits

The BSP loads the ACPI namespace and probes the trackpad with the existing
resource checks. On the supported ECDT profile it retains the namespace and
its backing for the life of the boot. A kernel worker owns runtime power
sampling and EC query dispatch. A sleeping interpreter lock covers complete
operations, including deferred notification callbacks and each EC transaction.
The ECDT layout and namespace identity are checked, and a nonzero EC `_GLK`
requirement excludes the device. Runtime callers use boot-pinned physical
mappings. Checked ACPI NVS and pinned resources serve reads. Runtime
SystemMemory writes are confined to Lenovo's boot-validated, reserved AML
debug ring. GPIO, PCI, System I/O and other non-EC writes retain the
committed S5 restrictions. Runtime AML allocations use the fallible small
kernel allocator.
Each EC transaction has a 50 ms ceiling. Each runtime batch has a 250 ms
interpreter budget, and committed S5 has a 15 s budget. An in-progress SMI
or hardware instruction can outlast the interpreter deadline.

The SCI transport supports FADT fixed-button events and the ECDT controller’s
GPE, using checked System I/O register spans and a level-triggered MADT route.
The interrupt masks the route and wakes the worker. The worker acknowledges
owned status bits, reads pending EC query codes, evaluates the corresponding
`_Qxx` methods, and drains ACPICA Notify work before rearming. Unsupported
or unserviceable SCI events mask the route and leave the worker polling the
checked EC every 100 ms. This checks the EC's pending-event bit directly and
keeps the two-second power sampling interval when no query is pending.
Generic non-EC AML GPE handlers and ECs requiring ACPI
Global Lock arbitration are outside the current transport. The designated
ThinkPad still needs a physical check that its `PNP0C0C` notification follows
the supported route.

Native storage is fenced, checkpointed and flushed before process retirement.
At the committed transition the power worker closes AML runtime admission,
waits for its current owner, and stops SCI delivery. It then quiesces the
native storage controllers and runs `_PTS(5)` as the sole interpreter owner
before PM1 soft-off. A failed preflight returns to the caller. A failure
after retirement is reported at the emergency console.

## Internal display

Fedora on the designated ThinkPad exposed a raw `intel_backlight` provider
with a maximum of 800 on the DG2 device at `03:00.0` and internal
`eDP-1`. The founder's input trace delivered both brightness keys through
Video Bus. Gultall uses standard ACPI video brightness notifications and
the `PNP0C0D` lid device. With one discoverable ACPI video bus it selects
OS-managed brightness through `_DOS`. It samples `_LID` during telemetry
polling as well as on lid notifications.

The P16 ACPI capture shows that `_Q14` and `_Q15` request one brightness
step up or down. The discrete firmware path uses `BRTN`, which can skip
the video notification depending on its display-routing state. For the
Lenovo `TP-N3T` EC profile with a validated DG2 panel, the worker accepts
one video notification during the query and applies the corresponding
step directly if firmware sends none. The fallback uses the existing
lid and PWM policy without writing to firmware display-routing state.
[P16 ACPI evidence](../qualification/evidence/thinkpad-hardware/p16_acpi/README.md)

The DG2 backend is scoped to the existing ThinkPad firmware platform
profile and Lenovo's matching PCI VGA function. It reads the assigned
64-bit register BAR without disabling scanout, then validates an active
panel-power sequencer and PWM controller. The observed PWM period defines
the raw range and active polarity. The backend owns only the PWM duty
register. Other register layouts, including an AUX-only backlight handoff,
have no PWM backend here. The image logs the detected period and polarity
for physical comparison.

The selected level is independent of whether the lid has blanked the
backlight. Closing the lid sets zero active duty and reopening restores the
selected level. The PWM controller, timing, scanout, session and jobs stay
running. Brightness keys move one tenth of the PWM period per press, with
one active tick as the lower bound. If firmware already moved the PWM duty
in the requested direction, the driver adopts that value. A change in
firmware PWM mode defers writes until the validated mode returns.

[ACPI video extension](https://docs.kernel.org/firmware-guide/acpi/video_extension.html) ·
[Intel backlight register definitions](https://codebrowser.dev/linux/linux/drivers/gpu/drm/i915/display/intel_backlight_regs.h.html)

## Userspace

`/sys/power` uses a fresh read-only snapshot per open. It emits a single
versioned JSON object followed by a newline, like the other `/sys` reports.

| Field | Values |
| --- | --- |
| `version` | `2` |
| `charge_percent` | Integer 0–100 rounded from remaining and last-full ACPI capacity, or `null` |
| `ac_connected` | `true` when connected, `false` when disconnected, or `null` |
| `battery_critical` | `true` when firmware reports critical, otherwise `false` |
| `panel_brightness` | M44b selected brightness in hundredths of a percent (1–10000), or `null` |
| `lid_close_sequence` | M44b boot-local u64 count of observed lid closures, or `null` |

The worker selects a unique present `PNP0C0A` battery and discovers the
`ACPI0003` power source. An empty slot does not make the selection ambiguous.
It reads `_BST`, `_PSR`, and the last-full capacity from `_BIX` or `_BIF` when
the extended package cannot supply a usable value. Both capacity methods
on the P16 call `GBIX`, which reads the 128-bit `SBDN` and `SBMN` EC fields.
ACPICA supplies a full buffer for those individual reads. The EC handler
fills it with serialized byte transactions within the controller's address
range. EC writes remain single-byte transactions.
An unsupported or failed reading is represented as unknown. The worker
refreshes telemetry after events and at two-second intervals. Firmware
retains control of charging. The desktop reads the snapshot once per second
and paints a shell-owned battery gauge next to the clock, in the same tray
row as app icons. The segmented fill and percentage show charge, and a plug
attached to the battery terminal identifies AC. The gauge uses amber for the
warning state and a neutral outline and em dash for unknown charge. The tray
can show the icon alone when space is limited. Crossing into critical status
or reaching 10% while on battery issues a warning to connect AC or shut down.

M44c's read-only `/sys/battery` emits one version 1 JSON object per open.
`sampled_at_ns` is the boot-monotonic timestamp at completion of the worker's
last successful ACPI batch. `ac_connected` follows `/sys/power`. `unit` is
`mWh` or `mAh` from the validated battery information package. `remaining`
and `last_full` retain firmware's unrounded capacity in that unit.
Unavailable fields are null. A failed or unsupported batch exposes no
timestamp. The snapshot is copied under the existing power lock and reads
issue no firmware calls. [Battery baseline procedure](M44c-BATTERY-BASELINE.md)

M45e adds optional fields to the version 1 battery snapshot. `present`
distinguishes a detected battery, a confirmed absence, and unavailable
discovery. `charge_percent` uses the same percentage as `/sys/power`.
`state` reports `charging`, `discharging`, or `idle` when unambiguous.
`rate` is the present rate in milliwatts for `mWh` or milliamps for `mAh`,
and `voltage_mv` is present voltage in millivolts. Unknown values are `null`.
Resource Monitor uses the timestamp to manage history and omit stale rates
and estimates. See [Resource Monitor battery telemetry](M38a-DESIGN.md#battery).

The verified control-method or fixed power button appears as a seat input
source. The compositor uses the existing Gultall Security dialog and
accepts the press only in the signed-in session when it is available for
local input. Cancel returns to the same session.

The protected local boot recovery shell gives direct foreground launches of
native `/bin/shutdown` and `/bin/reboot` authority for their respective
actions. Calls from unrelated processes and nested shells receive EACCES.
The action is installed before process publication and has no inheritance
or transfer mechanism. [Power syscall contract](SYSCALLS.md#call-54-local-power-and-logout-m32a)

## Unexpected power loss

Native ext4 can replay durable, checksummed committed JBD2 transactions on
the next mount. A successful `fsync` or synchronous write reaches the
ordered journal commit. Ordinary writes may still be pending, and unsaved
application buffers remain volatile. Recovery depends on the storage
device honoring writes and flushes, and cannot repair a failed device.
Orderly shutdown drains and flushes the mounted native volumes. Recovery
with an unmountable data volume still drains the mounted system volume.
[Journal and drain contract](ARCHITECTURE.md#m24-journaled-ext4-mutation)

## Qualification

Build a split test image with the ordinary power-request probe and run
`just qualify-m44 recovery <system> <data> <output>` under KVM. The guest
boots with the matching data PARTUUID and an invalid ext4 volume. The
driver checks the splash and kernel release, unrelated-process denial,
reboot, shutdown and byte preservation on the invalid disk.

Build a combined image with `GULTALL_M27_S5_TESTS=1`, then run
`just qualify-m44 power <system> <output>` with `iasl` on PATH. The
fixture supplies standard battery and AC AML, drives the emulated fixed SCI
button, and exercises committed S5 after native USB-root retirement. The
optional desktop phase exercises the running tray and session routing
using emulated power state and button events. The ThinkPad EC and internal
panel require the designated hardware.

The KVM USB fixture observed 75% on AC, 7% and critical on battery, and
unknown charge after reconnect. The graphical fixture rendered the warning
state, opened Gultall Security on an emulated press, cancelled and reopened
it, preserved the lock screen across another press, and accepted the normal
credentials. Signed-in restart and shutdown and pre-login restart and shutdown
were exercised under KVM. The split recovery fixture passed reboot and power-off
with invalid ext4 and denied both an unrelated process and a nested shell.
A copy of the production image with the primary data superblock cleared also
booted from emulated USB, rebooted, and powered off under KVM.

On the designated P16 Gen 2, the founder verified USB persistence, both AC
transitions, a live battery percentage, brightness adjustment in both
directions and display off/on with the lid. See the physical records below.
Remaining power checks are the low-battery warning, the short power-button
press with cancel, repeat and locked-session behavior, and recovery reboot
and actual power-off with an unmountable data partition. Run both brightness
keys through their limits on battery, checking one change per press.
Leave an unsaved edit open and have a background job record progress.
Close and reopen the lid at a middle brightness. Observe the backlight
going off and the previous brightness returning, then check that the edit
and job survived. Repeat after locking and confirm owner authentication
is still required. `just test-m44-panel` checks the level and lid policy
on the host.


## USB boot diagnosis

The `Starting processors...` splash follows the BSP's USB and PCI discovery.
System-volume selection uses the image's GPT identifiers. Linux's `/dev/sdX`
assignment is local to Linux. Processor release, APIC timer setup, and
root mount each have their own diagnostics.

`python3 tools/prepare_m44_boot_diagnostics.py <built-system> <new-image>`
copies the built image with an eight-second boot menu. The default entry
shows kernel boot logs before processor release. The other entries can
disable the DG2 panel probe, SCI setup, or both. SCI mode negotiation
now runs in the ACPI worker after CPU startup and the root mount. The
founder confirmed that the default diagnostic entry reached a usable shell
on the replacement USB stick. The old splash stall has no captured trace,
and subsequent logging identified the reason for the recovery shell.
The same default image mounted `/data` read-write and reached the desktop
with virtio graphics under KVM.

On the replacement USB stick, the default diagnostic entry selected xHCI
root port 7, mounted the system root read-only, and registered
`/dev/graphics-firmware`. The matching `/data` PARTUUID failed to mount with
`Io`, so init entered the local recovery shell. The image's data partition
passed a read-only ext4 check from the host and mounted read-write in KVM
through both USB and virtio. Subsequent testing identified the failed flush.

USB BOT command failures now identify reads, writes, and flushes in the
kernel log. Native ext4 reports the failing mount phase. An injected USB
flush rejection in KVM produced `USB storage flush failed: Rejected`,
then `ext4: system volume journal setup failed: Io`, then the recovery
shell. On the ThinkPad, `dmesg | grep USB` and `dmesg | grep ext4` show
those diagnostics from the updated image.

The founder reproduced `USB storage flush failed: Rejected` during ext4
journal setup on the replacement stick. The USB transport now requests
SCSI sense after a cache-flush rejection. A current Illegal Request with
ASC/ASCQ `20/00` for SYNCHRONIZE CACHE(10) triggers one attempt with
SYNCHRONIZE CACHE(16). A successful form is retained for that attachment.
Other sense codes, deferred errors and a rejected fallback retain the I/O
error. A validated short sense response is permitted while ordinary block
reads still require their full transfer. The read-write mount still
requires a successful cache flush.
[T10 SCSI sense assignments](https://www.t10.org/lists/asc-num.htm)

`just test-usb-bot` checks ordinary flush, successful fallback and reuse,
short descriptor sense, deferred sense, hardware error, and rejection of
both widths.


The founder's ThinkPad photograph from the fallback image confirms all 28
processors online, the system root mounted read-only, and firmware
graphics registered. The replacement stick returned current Illegal
Request `05/20/00` for SYNCHRONIZE CACHE(10), triggering the 16-byte
fallback, which returned the same sense. The reported data PARTUUID
`ARCHIVE-ID-063` matches the fallback image.

The attached SanDisk Cruzer Blade has that same data PARTUUID. Fedora
reports `write through`, and the host kernel log records `Write cache:
disabled` for this device. When both USB flush opcodes are rejected as
unsupported, Gultall now asks for the current SCSI caching mode page.
A complete response with write caching disabled allows the driver to
treat completed writes as persistent for that attachment. An enabled
cache, a missing or invalid page, or a command error leaves the flush
failed. QEMU verifies the normal USB mount and recovery after an injected
journal flush error. The revised image still requires a physical boot on
the Cruzer Blade.

The regular boot entry now dismisses the splash when the `/data` mount
selects recovery, before starting the input devices or init. The boot
log becomes visible automatically, and the local shell starts without
waiting for a splash key. The original stall has no kernel trace, so the
first observed recovery failure and the earlier firmware handoff change
remain separate observations.

On the revised image, the founder confirmed that the Cruzer Blade booted
and persisted files. AC unplug/replug changed the tray indicator and the
panel turned off and back on with the lid. The kernel reported unknown
charge with AC connected. The DG2 probe found a PWM period of 38787 and
the SCI route was masked shortly after startup. Brightness keys produced
no visible step. The firmware notification path with polling and the
revised battery discovery need physical retesting.

The next physical run reported `AE_SUPPORT` (`0x0f`) from battery capacity
evaluation and EC event service. The live battery status and AC reads
succeeded. The firmware debug ring previously used during S5 is now available
to runtime AML within the same checked reservation. This permits methods
that log through `MDBG` to finish. The guest fixture invokes `MDBG` from a
battery method and separately attempts an out-of-range write, which must
remain rejected. Repeated runtime resource denials report the access class
in the kernel log without printing firmware addresses. The later ACPI
capture identifies wide EC reads as a battery capacity requirement
independent of the debug ring.

On the P16 image built from `1af2b8be`, the founder saw the battery reading
change from 100% to 99%, adjusted brightness in both directions with
Fn+F5 and Fn+F6, and read `/sys/power`. The image tested was
`build/m44-p16-firmware/system.img` (SHA-256
`755cc1ca820fa08a03d27c9a4e19dba8afc97d1ad74a8fe6830c7472bdd74da6`).
This verifies the physical battery percentage update, brightness changes,
and access to the power report.
