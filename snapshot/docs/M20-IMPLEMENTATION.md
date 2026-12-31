# M20 implementation and qualification

## Firmware framebuffer

`just build-m20` adds the `firmware-desktop`
option to the Limine entry. The boot adapter reads it before releasing loader
memory. It opts in to `/devices/graphics-firmware` when the adopted framebuffer
has a valid 32-bit mode. Init discovers the adapter through the existing
graphics device interface. The regular build retains the current text and
two-head virtio test profiles.

The firmware reservation stays mapped in the permanent supervisor root with
its existing write-combining cache type. The mode is fixed for the boot.
Userspace supplies tightly packed BGRX pixels through the existing copied-frame
lease. The worker uses the same staged, validated damage spans as virtio
presentation and converts to the firmware channel masks and pitch. The firmware
backend needs one staging chain per lease, with no DMA backing or native GPU
driver. Partial staging allocation or a failed user copy publishes no pixels.

The graphics worker owns the switch from the text screen, first clears the
visible display, and serializes present and retirement. The framebuffer lock
covers at most one row or 1 KiB of writes at a time, and fences stores before
unlock. Text output continues updating its shadow while the graphics lease
owns the display. On release the worker clears and homes the console with
forced stores, then resumes unchanged-pixel suppression. This refresh matters
even for pixels already black in the shadow. The worker keeps the lease in
retirement through that switch and releases its staging storage before admitting
a new owner. Fatal output can revoke the graphical use of the aperture.

The system call descriptor layouts, registers, flags and wrapper functions
are shared with the virtio backend. The [syscall reference](SYSCALLS.md#graphics-device-ioctls-m16)
describes the two completion mechanisms and firmware splash arbitration.

## QEMU firmware check

Build with the firmware option, then run
`just qualify-m20`. The test boots without virtio GPU,
uses the emulated i8042 keyboard and a virtio test pointer, and takes the
splash, desktop, Terminal and recovered text pixels from the same firmware
scanout. It uses ordinary init, compositor, Terminal and shell programs.
This test exercises framebuffer ownership and presentation. The designated
ThinkPad remains the qualification target for built-in pointers, GOP,
rendering quality and responsiveness.

To prepare a USB artifact without selecting a disk, invoke the existing
`flash_gultall.usb_image` helper on the firmware-enabled FAT volume, or run the
following from the repository root:

```sh
PYTHONPATH=tools python3 -c 'from pathlib import Path; from flash_gultall import usb_image; from gultall import build; usb_image(build(diagnostics=True, firmware_desktop=True), Path("build/m20-firmware-usb.img"))'
```

The [physical checklist](THINKPAD-HARDWARE.md#m20-graphics-and-built-in-pointers)
covers the target display and the ordered pointer checkpoints.

## Trackpad checkpoint

The ThinkPad capture's DSDT defines `TPD0._INI`, which obtains its model and
bus settings from firmware NVS and computes interrupt resources from the
PCH pad configuration. `TPD0._CRS` can return an extended interrupt or a
GPIO interrupt based on that state. The current driver consumes the extended
interrupt path observed in the Fedora capture. The probe reports and omits
the device if the live resource is GPIO or otherwise outside its supported
IRQ contract.

ACPICA evaluates the real DSDT and SSDTs during the opt-in BSP boot phase.
It initializes the namespace, obtains the active `_CRS`, resolves the
controller's `_ADR`, invokes the HID-over-I²C `_DSM` and runs available
`_PS0` methods. The interpreter releases its namespace and temporary
allocations before AP publication. Its synchronous host provides the
SystemMemory, SystemIO, and PCI configuration address spaces. It maps
table data through the existing retained-firmware checks, keeps firmware NVS
on its permanent RAM mapping, and uses the device cache policy for MMIO.
Temporary multi-page buffers use a separate virtual slot with individually
owned pages and rollback on partial allocation. This boot-only port excludes
SCI, GPE, global-lock and runtime power-management services. Operation regions
that require an embedded-controller or GPIO host handler remain unsupported.
[ACPICA pin and license](../vendor/acpica/README.md)

The Intel LPSS backend checks the active controller against the captured
PCI vendor, device and subsystem IDs. It discovers its BAR, puts the
function in D0, programs DesignWare Fast-mode timing and uses programmed I/O
with bounded FIFO completion. PCI bus mastering, controller DMA and INTx
stay disabled. The ELAN attention line uses a separate level-triggered I/O
APIC route. Interrupt context masks the line and wakes the driver. The sole
worker owns commands, reset completion and reports, and unmasks the route
before sleeping. The aperture and configured vector stay boot-owned.
An initialization or transport failure masks attention, disconnects the
source, releases its buffered input and holds the controller in reset.
[Intel LPSS controller layout](https://github.com/torvalds/linux/blob/master/drivers/mfd/intel-lpss.c)

The HID driver reads the device's descriptor at the AML-provided register,
checks `04f3:320b`, validates the report description against the captured
679-byte layout, and selects touchpad mode with surface and button reporting.
It sends relative X/Y and physical left click through `/devices/relmouse-elan`
and the existing input and seat path. It retains the primary contact by ID
and uses a fresh baseline when it changes. Four sensor units yield one
pointer pixel, with fractional motion retained for the same contact. M21
adds [two-finger vertical scrolling](M21-IMPLEMENTATION.md#menu-and-scrolling)
through the existing relative-wheel reports. The driver implements
single-pointer motion and physical click, including a
held click during motion. A confident single-finger contact that lifts
within 180 ms and stays within 2 mm emits a left press and release. A
physical click, an additional finger, a report gap, or a change in seat
membership cancels the tap. The operating-system ABI and both native wrappers
describe the same relative pointer reports and seat semantics.
[ThinkPad pointer capture and protocol](M20-THINKPAD-POINTERS.md)

The QEMU SSDT in `tools/fixtures/m20-trackpad.asl` exercises resource discovery
with an AML-computed address, GSI, and descriptor selector, including a
multi-page interpreter allocation. Compile it with `iasl -p build/m20-trackpad
tools/fixtures/m20-trackpad.asl` and run
`just qualify-m20 --ssdt build/m20-trackpad.aml`. The guest evaluates the injected AML
and rejects the controller identity on QEMU. The actual trackpad must supply
physical descriptor, controller and IRQ evidence. To replay the Fedora frames,
set `GULTALL_ELAN_CAPTURE` to the raw capture path and run
`cargo test -p gultall-core --test elan_replay -- --ignored --nocapture`.

## Physical qualification order

Use the prepared firmware-desktop USB image on the designated P16 Gen 2.
Record the boot splash, GOP geometry/pitch/masks and the AML, ELAN and input
registration lines. Verify that ELAN reset completes through IRQ delivery and
that the report descriptor matches. Use the trackpad to click, drag, resize,
launch two Terminals, maximize, minimize, recall and restore. Type native
shell commands and exercise ANSI control sequences. Verify a held click while
moving, movement after finger replacement, and simultaneous keyboard input.
Record a physical pass or the first failed stage. Complete the TrackPoint
checkpoint and dual-pointer coexistence once the trackpad checkpoint passes.

The founder verified trackpad cursor motion, physical click, dragging and
resizing, two Terminal launches, and maximize, minimize, recall and restore
on the designated ThinkPad. The tap policy and the TrackPoint were added
after that test.

## TrackPoint checkpoint

The desktop and diagnostic boot profiles discover ISA IRQ 12 from the
MADT and reserve that I/O APIC entry before the ELAN attention route. The
BSP identifies the Elan TrackPoint with bounded AUX `F5` and `E1` exchanges,
then enables reports with `F4`. Both routes are masked during commands. The
AUX reply loop puts unrelated keyboard bytes into the existing capture queue.
Device registration, task allocation or probe failure leaves the keyboard
available and restores the keyboard-only configuration.

The two IRQs serialize access to the controller's shared status/data latch
and route bytes by the AUX tag to separate 64-byte FIFOs. Independent
workers publish input. The AUX worker assembles standard three-byte packets
and sends X/Y and left, right and middle button transitions through
`/devices/relmouse-trackpoint`. A parity error, queue overflow or lost packet
alignment disconnects the affected source and invalidates its held state.
The driver attempts to inhibit a failed port and keeps its shared-controller
IRQ available for stale bytes so its sibling can continue. Runtime probing
and hotplug are outside the boot-lifetime driver.

To exercise the AUX path with QEMU's standard PS/2 mouse, build with
`GULTALL_TRACKPOINT_TESTS=1 just build-m20`
and run `just qualify-m20 --ps2-pointer`.
The opt-in build accepts a standard mouse after the emulated device declines
TrackPoint identification. The physical boot image binds only the Elan
variant. The guest uses its ordinary desktop and keyboard. QMP supplies
relative mouse movement and buttons to the controller.

`just qualify-m20-recovery` runs the native raw-input and seat tests,
including the shared pointer loss path and registration retirement with
allocations denied. The fixture uses a test input source and exercises the
production raw and seat interfaces.

## Pointer failure diagnostics

The founder confirmed that the first USB image reaches the ThinkPad desktop
and accepts built-in keyboard input. Both built-in pointers were inactive.
The subsequent diagnostics established the failures recorded below.

Select **Gultall trackpad diagnostics** from the USB boot menu. The diagnostic
image defaults to this entry. It runs the same trackpad probe and I²C worker
while keeping the text console visible. At the shell prompt, take a photo of
the last lines beginning with `AML` or `ELAN`. If the trackpad reports
`ready`, touch the pad once and check for `ELAN first touch received`.
These lines distinguish AML lookup and resource errors from PCI, bus, HID
reset, and report delivery faults.

To rebuild the diagnostic USB artifact from the repository root:

```sh
PYTHONPATH=tools python3 -c 'from pathlib import Path; from flash_gultall import usb_image; from gultall import build; usb_image(build(diagnostics=True, trackpad_diagnostics=True), Path("build/m20-trackpad-diagnostics-usb.img"))'
```

The other boot menu entry starts the ordinary desktop with the same
kernel. The text entry also reports TrackPoint registration, or the
probe failure, and logs receipt of its first packet.

To check right click from the desktop, open two Terminals and right-click
the exposed title bar of the inactive Terminal. Its title bar takes the
active color. The text entry prints `I8042 TrackPoint first right press
received` on the first right press if a controller-level check is needed.

If either entry stalls before `BOOT_RECLAIM`, capture the last `BOOT SMP`
line. These checkpoints show the release of secondary processors, the
bootstrap processor's timer setup and entry to loader-memory reclaim.
The bootstrap processor reports pending APIC IDs and their startup phase
if processor adoption takes longer than the normal path. The TrackPoint
route and commands are programmed after all processors adopt kernel state.

### PCI BAR assignment on the ThinkPad

The diagnostic image found the live 400 kHz ELAN device at address `0x15`
with active-low, level-triggered GSI 53. It stopped at `map PCI BAR`.
The prior Fedora boot trace shows that `00:15.0` had a sized 4 KiB
64-bit BAR at address zero and Linux assigned it during PCI enumeration.

The probe now retains the size of an unassigned BAR. For this root-bus
controller it obtains a fixed, positive-decode 64-bit PCI memory window from
the parent root bridge's evaluated `_CRS`. It chooses an aligned aperture
outside the boot memory map, existing kernel mappings, programmed bridge
windows and conservative bounds on assigned BARs. Sizing or relocating
other devices would temporarily change firmware display decode, so their
registers are read only. The controller's BAR is written and read back with
decode disabled, then memory decode is enabled for PIO. Failure or shutdown
clears a software-assigned BAR after disabling decode. An already assigned
BAR continues through the existing mapping path.

Use `build/m20-trackpad-bar-usb.img` for the follow-up physical run. If
`ELAN first touch received` appears after touching the pad, reboot into the
**Gultall** entry to exercise it on the desktop. If it stops sooner, capture
the last `ELAN` lines, which include the root window and the failed stage.


### Runtime HID input recovery

On the next ThinkPad run the driver passed PCI assignment, HID reset and
mode selection, then reported `Invalid at read HID input`. That stage had
combined I²C transfer and report validation errors.

The driver now distinguishes failed transfers from completed but malformed
reports. Empty input and ELAN's no-data sentinel are ignored, and low-confidence
contacts do not contribute coordinates or invalidate a confident contact.
A malformed frame invalidates current source and seat snapshots and drops the
motion baseline. A held button must be released before it can produce another
press. After eight malformed reports without an intervening valid touch report,
the driver disconnects to bound repeated service of a failing attention line.
The first and last malformed frame in a burst are logged with the validation
reason and four framing bytes. The input and seat ABI layouts and both native
wrappers retain their existing synchronization and error interfaces.


### Unsolicited attention and diagnostic console

The next physical boot showed a rejected length in a completed 31-byte
transfer, then a zero-length report while no host reset was pending. The
worker now uses a zero length to acknowledge only an outstanding host reset.
Unsolicited empty attention preserves source state and keeps the driver
attached. Repeated empty reads back off while the IRQ remains masked. A
valid touch report restores the initial delay. Malformed framing still
uses the input loss path.
[Linux HID-over-I²C receive and reset completion](https://github.com/torvalds/linux/blob/master/drivers/hid/i2c-hid/i2c-hid-core.c)

After initial boot, the diagnostic profile uses the regular text-console
font for kernel and userspace output. A preemptible console lock keeps
each complete write together across CPUs. Interrupt or other atomic
contexts use serial output during this phase. The splash and fatal
diagnostics retain their early bitmap rendering, and normal boots
retain their existing console policy.
