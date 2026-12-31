# M27 USB root integration

`just build-system` makes one disk image with `system-disk=auto` and a
nonzero `system-mbr-id` in the Limine entry. The builder writes the same
ID into the MBR. The boot selector accepts the supported virtio-blk or
xHCI controller when exactly one is present. Existing explicit PCI
selectors still work, and an explicit USB-root selector requires an ID.
The boot worker verifies the expected MBR identity and validates the
partition bounds before mounting ext4 or performing recovery. The ID
distinguishes system images for device selection. It provides no media
authentication.

The QEMU USB path is enabled for the emulated q35 controller. It starts
with known legacy functions quiesced and rejects an unaccounted bus
master. The real xHCI controller runs only after VT-d accepts its domain.
The boot mount worker uses the same `block::Device` handoff, ext4 root,
VFS namespace and `/boot/init` launch as virtio. QEMU USB qualification
uses the PS/2 console and copies the common image with a shorter Limine
timeout. The standard QEMU path retains the graphical virtio desktop.

One USB device owns the controller and its DMA pages for the boot. A
sleeping lock covers a complete BOT exchange. While DMA is pending, the
caller polls for a short interval before using the scheduler deadline.
Other processes and devices can make progress. Range failures or
cancellation before a write report no submission. An incomplete or
invalid BOT exchange closes admission and stops the controller under the
sleeping lock, keeping DMA backing pinned. A validated command rejection
returns an I/O error and leaves the exchange stream available to later
requests. Either failure during a write can leave data on the medium,
including any completed prefix. Flush sends SCSI `SYNCHRONIZE CACHE` with
immediate completion disabled. If both flush opcodes are unsupported,
the current SCSI caching mode page can establish that completed writes
are already persistent. This requires the device to report its write
cache disabled. A failed flush with durability unconfirmed aborts power
preflight. The caller can retry the power request after I/O succeeds.

The ThinkPad profile matches the observed host bridge and Lenovo chipset
xHCI PCI identities. It requires a segment-zero include-all VT-d unit
with hardware read and write draining. Before translation is enabled, early
boot rejects unaccounted bus masters, revokes bus mastering on the known
endpoints and then on the bridges, and waits for PCIe Transactions Pending
to clear. CPU memory and I/O decoding remain available for the firmware
desktop. Boot discovery uses xHCI Supported Protocol capabilities and port
status to probe directly connected high-speed and SuperSpeed devices on
the selected controller. It accepts SCSI Bulk-Only storage with 512-byte
logical sectors. Probe reads the MBR and rejects duplicate configured disk
identities before mounting. The mount worker still validates the entire
partition layout and checks the identity again before ext4 recovery.

Only one hardware slot owns the shared endpoint contexts and transfer
rings at a time. After rejecting a device or putting a match aside to
check another port, the driver waits for Disable Slot completion before
clearing or reusing the contexts and rings. It resets and rechecks a
previously released match before publishing the boot device. If the slot
cannot be retired, boot stops the controller and keeps DMA backing pinned.
Boot probes may configure a USB interface and read capacity and sector
zero. Filesystem writes and cache flushes begin only on the selected disk.
Hubs, controllers outside the supported platform, and hot-plug are outside
this boot path.

The first ThinkPad run reached the desktop from its USB root and retained
a saved file across an orderly reboot. TrackPoint and its buttons worked.
The ELAN trackpad did not respond. The kernel log now retains the AML
discovery or ELAN probe failure stage, successful probe and HID readiness,
and any later driver failure. It also records USB readiness and the ext4
root mount. Both `dmesg` and `cat /devices/klog` replay normal public
kernel diagnostics from early entry. Before the shared clock is ready,
records display timestamp zero in insertion order. Logs include boot
stages, memory totals, firmware table validation, hardware discovery,
and driver startup. Address-bearing debug messages, raw firmware
interpreter output, and console input or output use their private sinks.

The first physical log showed ACPICA discovery missing ELAN0685 before
I²C or IRQ setup. On an enumeration miss, the diagnostic checks the
designated trackpad namespace node and reports the evaluation status
of its hardware ID and presence flags. The next physical run showed
that ACPICA could not resolve the node. The earlier firmware capture's
DSDT declares it beneath `I2C0`.

Boot now uses one BSP-owned ACPICA session for trackpad resources and
S5 data. When trackpad discovery is enabled, it installs the checked
SystemMemory handler before loading AML. It probes trackpad resources
before reading S5 and tears down the interpreter before AP startup.
The ordinary ACPI presence check governs probe. On a namespace miss,
the log also identifies the parent lookup and DSDT length and revision.
The founder verified trackpad swipe, tap, and double tap on the ThinkPad
with the single-session build. Gultall reported I²C address `0x15` and
GSI 53. USB-root reboot and persistence passed again.

## ThinkPad S5 preparation

The captured `_PTS(5)` reaches the embedded controller and Lenovo SMI
methods. The designated USB-root profile validates the ECDT port layout,
resolves the ThinkPad's EC namespace node, and checks that the device
does not require the ACPI Global Lock. When that setup succeeds, the
kernel retains the boot ACPICA namespace and its backing.

After a successful native storage flush and userspace retirement, the
committed shutdown stops xHCI and clears its bus mastering. The
restricted VT-d domain and its backing remain active and pinned. The
sole AML caller connects the EC operation region and runs `_PTS(5)` in
thread context, then uses the existing FADT PM1 soft-off sequence.
Interrupt-driven EC work is outside this profile. EC transactions poll
for at most 50 ms each. The firmware permits up to about five seconds
of polling per Thunderbolt mailbox exchange and can try two ports.
The interpreter checks its 15-second
deadline between AML operations. A hardware I/O instruction or SMI
already executing in firmware cannot be interrupted by that deadline.

The one-shot executor uses checked, existing ACPI NVS mappings and
supports the audited POST and APMC port accesses. At boot it reads
`GPI0._CRS`, validates the descriptors against the captured chipset
GPIO aperture and memory map, then pins those uncached resources with
their declared write permissions. It also pins the validated segment-zero
MCFG window as uncached ECAM. Runtime `SystemMemory` and `PCI_Config`
accesses share the ECAM backend and can read standard or extended
configuration space.

Lenovo's `ADebTabl` SSDT provides a firmware debug ring used by `_PTS`
through `MDBG`. The boot host reads its named start and end and pins the
declared 64 KiB buffer only if the firmware inventory reserves the
entire range. The same resource lookup enforces the boundary at
shutdown. This keeps the firmware's logging path available when it
runs alongside shutdown methods.

Writes are scoped to the two-dword firmware mailbox on the validated
Maple Ridge bridge and to power-state bits in RP09's PCI power
management capability. They require clear bus-master bits on the
written function. The shutdown interpreter owns this access after the
storage checkpoint, USB halt and userspace retirement. The GPIO and
ECAM mappings are pinned at boot, and the executor allocates no new
physical mappings at runtime. Runtime allocations
use the existing small kernel allocator. Retained boot-only mappings
are pinned until power-off. If firmware preparation fails after commit,
the kernel reports the failure on the emergency console and halts.
The existing shell and desktop power entry points and syscall bindings
use the same authority and failure contracts.

QEMU can exercise the one-shot path with
`GULTALL_M27_S5_TESTS=1 just build-system` followed by
`python3 tools/qualify_m27_s5.py --image build/gultall-system.img --output build/m27-s5-qualification`.
That fixture image enables the path for emulated USB root with the test
ACPI tables. The normal image enables it for the designated ThinkPad
profile. On the ThinkPad, the founder confirmed full power-off from the
USB-root desktop and verified that a saved file survived the next boot.
The founder then edited the file and confirmed it survived a guest reboot.
[Physical procedure](M27-SHUTDOWN-TEST.md) · [M44 replacement gate](../qualification/debt/ACPI-001.md)
[ThinkPad evidence](../qualification/evidence/m27/thinkpad-handoff.md) · [M29a migration gate](../qualification/debt/DMA-001.md)
