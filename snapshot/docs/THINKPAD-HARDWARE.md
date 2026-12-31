# ThinkPad hardware planning evidence

This record supports the current [milestone contracts](../milestones/README.md). It records Linux observations from the founder's target, design implications, and questions to resolve at each consumer. It does not establish Gultall hardware support or acceptance. Numbering follows the founder-approved 2026-11-15 M14/M15 exchange and the 2026-11-16 M15 and M19 subdivisions. Historical implementation and review records retain their original numbering.

## Evidence and target

The [evidence index](../qualification/evidence/thinkpad-hardware/README.md) records provenance, the original archive hash and retained captures. Capture time was 2026-11-16 02:26:40 UTC (November 15 locally).

- Lenovo ThinkPad P16 Gen 2, type `21FACTO1WW`; BIOS `N3TET55W` 1.55, dated 2024-06-28.
- Intel Core i7-13850HX; Linux reports 20 cores and 28 logical CPUs, one NUMA node, approximately 31 GiB usable RAM (nominally 32 GiB).
- Linux booted via UEFI with Secure Boot disabled.
- PCI, USB and driver identities below come from this particular capture. Unlisted devices are not proven absent from all firmware configurations or external accessories.

## M14: shell, clock and boot

**Evidence:** [serio](../qualification/evidence/thinkpad-hardware/serio.txt), [input devices](../qualification/evidence/thinkpad-hardware/input-devices.txt), [clock policy](../qualification/evidence/thinkpad-hardware/clock-policy.txt), [RTC](../qualification/evidence/thinkpad-hardware/rtc.txt), [clock sources](../qualification/evidence/thinkpad-hardware/clocksources.txt), and [kernel excerpts](../qualification/evidence/thinkpad-hardware/kernel-log-excerpts.txt).

The built-in keyboard is `LEN0071` / `PNP0303`, attached to i8042 KBD through `atkbd`, with ports `0x60`/`0x64` and IRQ 1. Linux identifies an AT Translated Set 2 keyboard and reports a keylock warning. This establishes an actual PS/2 interface rather than an assumption based on machine age. AUX is separately occupied by the TrackPoint.

Linux selects TSC, exposes ACPI PM as an alternative, and explicitly disables HPET as dysfunctional in PC10. The CMOS RTC reports BCD, 24-hour mode and a healthy battery. RTC time agrees with synchronized Linux UTC at capture; `/etc/adjtime` specifies UTC. Gultall already calibrates TSC but does not qualify it as sharing an epoch across CPUs; its shared monotonic path therefore currently depends on HPET. Linux's warning is a reason to investigate, not proof of failure under Gultall's current idle policy.

**Open questions / qualification:**

- What physical keyboard layout and firmware Fn/Ctrl settings should the initial translation support? How should the observed keylock state affect initialization?
- What discovery/resource policy, controller translation mode and scan-code decoder will Gultall use? Verify IRQ routing, command/ACK handling, extended keys, releases, modifiers, overflow recovery and isolation from AUX traffic.
- Can TSC provide a verified shared epoch and accurate rate across all online CPUs, migration and the supported idle states? Establish boot ordering and source-selection/failure behavior before wall-clock consumers start. If unsuitable, what qualified alternative is used? ACPI PM is observed but is not currently a Gultall backend.
- What drift tolerance and observation interval will physical clock qualification use? Verify RTC anchoring, advancing `now`, delayed respawn/deadlines and continued input while idle and under load.
- Which current Gultall image boots successfully, and how will repeated boot/input/failure demonstrations be captured? Physical layout, boot results and iteration logistics are not supplied by the Linux capture.
- Linux exposes a PCI management-redirection 16550A as `ttyS4`, I/O `0x4020`, IRQ 19. Is it accessible for diagnostics? Do not assume a physical serial connector or a usable COM1 path.

## M15a: text-terminal ANSI support

**Evidence:** M14's keyboard/framebuffer path is the physical integration foundation; no additional controller is needed for ANSI output. M15a now has [implementation contracts and a physical procedure](M15a-IMPLEMENTATION.md) and [QEMU evidence](../qualification/evidence/m15a/README.md); the founder has since [confirmed M15a physical validation](../qualification/evidence/m15a/physical/founder-confirmation.md) following the review checklist. Independent milestone acceptance remains pending.

**Open questions / qualification:** Review parser/state ownership in the existing console and future reuse by M19c. Qualify the build-time-generated JetBrains Mono NL Regular/Bold bitmaps at the selected cell size on the physical display, including weight distinction, punctuation, ambiguous characters and clipping. Verify bold, normal/bright foreground and background colors, reset/default colors, cursor movement and visibility, erasure, scrolling attributes, split writes and malformed-sequence recovery on the actual display. Confirm usable shell editing and unchanged boot/diagnostic behavior. QEMU results cannot satisfy the physical gate.

## M15b: command documentation

**Evidence:** M14's keyboard/framebuffer path is the physical integration foundation; no additional controller is needed for ELF metadata or `man`.

**Qualification policy:** The founder permits QEMU-only independent acceptance of M15b. No physical run is required or claimed here. The approved design covers command definitions, generation/parsing, ELF inspection and documentation identity/lookup; implementation is explicitly on hold. At M15d, physically exercise integrated `ls`, `cat` and `gultallsay` manuals and their error paths through the pager, preserving utility behavior, shell/environment/clock and startup/version reporting. Earlier QEMU acceptance does not establish physical qualification.

## M15c: rich manual rendering

**Evidence:** Uses M15a's qualified ANSI console and M15b's embedded manuals; no new controller is needed. No M15c physical execution is claimed.

**Qualification policy:** The founder permits QEMU-only independent acceptance of M15c. Its design is approved for implementation, with implementation explicitly on hold. No physical run is required or claimed for this acceptance. At M15d, qualify the integrated renderer's Markdown layout, tables, colors/bold, wrapping/scrolling, plain output, clean allocation errors and checked restoration on the real panel; inspect `ls`, `cat` and `gultallsay` manuals and subsequent shell commands.

## M15d: interactive manual paging

**Evidence:** Uses the built-in keyboard and existing seat path with M15c's renderer. The founder subsequently confirmed M15d physical validation; see the report linked below.

**Qualification policy:** M15d requires QEMU qualification and explicit ThinkPad approval based on physical validation. Its focused design was released for implementation by the founder on 2026-11-16. The founder subsequently [confirmed physical validation](../qualification/evidence/m15d/physical/founder-confirmation.md) after receiving [the M15d checklist](M15d-HARDWARE-TEST.md). Independent milestone review and acceptance remain pending.

**Physical checks:** Run long manuals through the init-started shell; use Space/Page Down, Page Up, arrows and q. Verify page boundaries, loss/error recovery, checked restoration, plain mode and return to shell without replaying pager keys. Exercise subsequent shell editing/commands and preserve environment/clock/startup/version behavior.

## M15e: proper console and input handling

**Evidence:** Builds on the qualified console, keyboard/seat and foreground pager paths. No M15e design or physical execution is claimed.

**Qualification policy:** M15e requires QEMU qualification and explicit ThinkPad approval based on physical validation. Its detailed architecture remains unapproved.

**Physical checks:** After the required design review, physically qualify handle-addressed console operations and foreground input ownership/recovery through init, shell and pager. Verify retained authority cannot consume input after handoff/revocation, owner exit/crash recovery and preserved diagnostics/startup/version. Review keyboard/pointer contracts together; actual pointer drivers arrive at M16 (QEMU) and M20 (ThinkPad). No emulator result substitutes for the physical console/keyboard gate.

## M20: graphics and built-in pointers

**Evidence:** [PCI inventory](../qualification/evidence/thinkpad-hardware/pci.txt), [input inventory](../qualification/evidence/thinkpad-hardware/input-devices.txt), [serio](../qualification/evidence/thinkpad-hardware/serio.txt) and [kernel excerpts](../qualification/evidence/thinkpad-hardware/kernel-log-excerpts.txt).

The display adapter is Intel Arc Pro A30M / DG2 `8086:56b0`. Linux initially registers a firmware framebuffer, then takes over with `i915` and loads GPU firmware. This supports retaining M20's UEFI-framebuffer/software-composition approach; it does not qualify Gultall's output or require native acceleration.

The trackpad is ELAN `ELAN0685:00`, HID ID `04f3:320b`, on Intel Serial IO I²C controller `8086:7a4c` (`00:15.0`), using the Linux `intel-lpss` / `i2c_designware` path. It exposes mouse and touchpad input functions. The separate Elan TrackPoint uses i8042 AUX, IRQ 12, through `psmouse`.

**Required order:** Support both built-in devices. Qualify the I²C HID trackpad first, then the i8042 TrackPoint, and then their coexistence with the keyboard. An external mouse is not a replacement acceptance path. M20 remains one milestone with these checkpoints.

**Open questions / qualification:**

- Resolve I²C controller MMIO, clocks/reset/power requirements, device address, HID descriptor location and interrupt/GPIO resources from the captured ACPI tables. Capture the actual HID/report descriptors before finalizing translation and contact-to-pointer policy.
- Define supported trackpad motion, button/click and scrolling behavior, coordinate conversion and contact handling; do not implicitly promise gestures or full multitouch UI support.
- Establish the TrackPoint protocol, initialization and button reporting needed on this exact device. Keep shared i8042 command handling safe while keyboard and AUX interrupts coexist.
- Confirm physical UEFI framebuffer dimensions, stride, pixel format and surface mapping lifetime. Exercise M19d's work-driven scheduling and damage-based repaint on the physical display during typing, pointer motion and window movement. Determine usable TrueType sizes on the actual panel through M19a/M19b physical integration.
- Does this implementation introduce DMA or new interrupt-controller dependencies? Apply the review below where needed. USB host/HID support need not be brought forward solely for an external mouse.

## DMA and interrupts

**Evidence:** The [kernel excerpts](../qualification/evidence/thinkpad-hardware/kernel-log-excerpts.txt) show Intel VT-d platform opt-in, translated IOMMU domains, interrupt remapping and x2APIC under Linux; the source archive contains DMAR and APIC tables. The capture reports approximately 32 GiB of RAM, so device buffers can lie above 4 GiB.

**Consumers and open questions:** M22's block/DMA design should allow the address-width and ownership needs of physical controllers. Before the first physical DMA consumer (M20 if applicable, otherwise M27), determine actual firmware handoff state and the required DMA address translation, cache policy, bus-master enablement, interrupt/MSI routing and buffer lifetime. Revisit for M29a NVMe, M51a networking and M54b audio. Linux behavior does not itself mandate implementing a complete IOMMU subsystem, nor justify assuming an untranslated physical-address DMA environment. M56a must separately review device authority; process sandboxing does not automatically provide DMA isolation.

<a id="m26-and-m43-power-transitions"></a>

## M26 and M40b: power transitions

**Evidence:** UEFI boot and the captured FACP/DSDT/SSDT tables provide a basis for inspecting reset and power-off mechanisms. Linux discovers an embedded controller and ACPI power devices.

M26 supplies the shared shell and desktop operations. QEMU qualification
covers orderly service teardown, storage flush failure, and both power
transitions for M26 acceptance.

M27 acceptance requires actual shutdown to power-off and reboot on the
designated ThinkPad while running from the writable USB root filesystem.
Verify persistence across both transitions. The firmware's reset register,
S5 types, and embedded-controller dependency are recorded in the
[M26 firmware inspection](M26-IMPLEMENTATION.md#platform).

M30a exercises persistence on internal storage. M40b retains the power
operations under the authenticated session's power policy. Battery reporting
remains M44.

## M27 and M45: USB storage

**Evidence:** [PCI](../qualification/evidence/thinkpad-hardware/pci.txt) and [USB topology](../qualification/evidence/thinkpad-hardware/usb-tree.txt) show chipset xHCI `8086:7a60` and Maple Ridge Thunderbolt-associated xHCI `8086:1138`. A Transcend `8564:4000` card reader is attached to the chipset's SuperSpeed bus, bound to Linux `usb-storage`, not `uas` in this capture.

M27's follow-up identifies the preferred Patriot stick on the right USB-A
port and the secondary Transcend reader on the left. A Gultall diagnostic boot
recorded the physical VT-d handoff before driver discovery.
[M27 hardware capture](../qualification/evidence/m27/thinkpad-handoff.md)

**Open questions / qualification:**

- M27: choose and identify the boot medium and physical port; confirm descriptors, storage transport and block/flush behavior. The reader is a concrete candidate, not an approved destructive test target. Firmware loading an image does not establish Gultall's own USB root support.
- M27: implement host discovery, enumeration, transfer ownership and error recovery with the DMA/interrupt policy above. Determine which controller/ports are required; distinguish direct USB attachment from Thunderbolt tunnels and dock authorization.
- M45a: test insertion/removal, unmount, outstanding-I/O cancellation and surviving root-volume operation using a second device. Which additional media exercise the native filesystem, FAT32 and exFAT? Neither the internal Realtek `10ec:5261` PCIe card reader nor Thunderbolt hotplug is automatically covered by USB mass-storage support.
- M45b: record the USB HID keyboard and mouse used on the ThinkPad. Exercise disconnect and reconnect alongside the built-in keyboard, trackpad and TrackPoint, including removal with a modifier or mouse button held.
  Follow the [USB input qualification procedure](M45b-USB-INPUT.md#qualification).
- M45c: qualify a USB 2.0 hub and both logical sides of a USB 3.0 hub on
  the native ThinkPad controller. Use the available USB wireless mouse
  receiver and record topology and negotiated speeds. QEMU covers the
  separate USB keyboard and mouse and the composite keyboard/mouse case.
  Follow the [hub qualification procedure](M45c-USB-HUBS.md#qualification).
- M45d: identify a SuperSpeed test drive or enclosure with `Driver=uas`
  in Fedora's `lsusb -t`. Record the model and VID:PID and qualify UAS both
  directly and through the M45c SuperSpeed hub.

For the [FS-010 request count](../qualification/debt/FS-010.md), build
with `GULTALL_M44C_IO_TRACE=1`. The RAM-backed kernel log includes
`M45A_BOT` records for completed command attempts, with the controller
PCI address, root port, BOT tag, SCSI opcode, disk-relative LBA for reads
and writes, requested payload length, and result. An LBA can be attributed
using the recorded GPT ranges. Cache synchronization applies to the whole
logical unit. A rejected command or failed transport is recorded separately
from successful byte transfer. The log also identifies the current task and
any tracked settings-file operation. Capture bounded windows from
`/dev/klog` and retain them in RAM or on a different device. Exclude windows
where the log wrapped before collection. Compare boot, sign-in, idle and
controlled I/O on the same media. Evaluate settings polls separately from
device-internal activity, which cannot be inferred from the command counts.

## M29a, M30 and M61: NVMe and installation

**Evidence:** [PCI inventory](../qualification/evidence/thinkpad-hardware/pci.txt) identifies SK hynix `1c5c:1959` at `06:00.0` and Samsung `144d:a80b` at `07:00.0`. [Kernel excerpts](../qualification/evidence/thinkpad-hardware/kernel-log-excerpts.txt) show both controllers active. The full log shows existing partitions on both. Linux allocates a 64 MiB host-memory buffer for the Samsung device and reports ignoring bogus namespace identifiers. Both controllers have a Linux simple-suspend quirk; suspend is not thereby added to Gultall's scope.

The 2026-11-22 Linux capture includes Identify Controller and Namespace output, feature values and both GPT maps. Each controller exposed NSID 1 with 512-byte logical blocks, volatile write cache enabled and Linux FUA enabled. Samsung reports that Flush requires a specific namespace. SK hynix also supports the all-namespaces Flush. Use the selected namespace ID for controlled flush testing on either drive. [Original Linux report](../qualification/evidence/thinkpad-hardware/m29a-nvme.txt)

| Drive and PCI function | Capacity in bytes | Firmware | Linux maximum request / allocated I/O queue pairs | Existing partitions |
| --- | ---: | --- | --- | --- |
| Samsung MZVL4256HBJD-00BLL, `07:00.0` | 256,060,514,304 | DL2QHXC7 | 128 KiB / 16 | One LUKS partition with Btrfs on the unlocked mapping |
| SK hynix HFS001TEJ9X162N, `06:00.0` | 1,024,209,543,168 | 51730A10 | 256 KiB / 28 | EFI at `/boot/efi`, ext4 at `/boot`, LUKS with Btrfs visible at `/home` |

**Open questions / qualification:**

- M29a: the Linux register queries returned Invalid Command Opcode. The founder's Gultall boot capture records queue limits of 1024 entries for SK hynix and 512 for Samsung, with a 4096-byte minimum memory page on both. The queue counts in the table describe the Linux allocation. The Samsung used a 64 MiB host memory buffer. SK hynix advertised zero preferred/minimum HMB size and rejected the HMB feature query. Verify the supported I/O and flush paths in Gultall. [Physical CAP record](../MILESTONE_HANDOFF.md#corrective-handoff-for-independent-re-review)
- M29a: the capture identifies both encrypted Btrfs mappings but does not establish whether they belong to one filesystem. Record Btrfs filesystem membership if needed to assess which data a single-disk operation affects. Identify the exact disks approved for repartitioning or partitions approved for formatting before physical preparation.
- M29a: use the USB-booted Gultall shell to prepare authorized targets as needed, then qualify both drives for DMA, completion, interrupt handling, safe failure and controlled I/O. Prefer mounting a selected Gultall-compatible ext4 filesystem from each drive concurrently under `/mnt`. The USB volumes continue to supply `/` and `/data` until installation.
- M30a: identify the chosen boot disk and its EFI and root partitions. Record whether `/data` uses a partition on the boot disk or the second NVMe. If the second disk is reserved for an external mount, record its existing partition identity and a file to check after installation. Correlate selections with namespace and partition identities despite the reported identifier quirk, then verify independent UEFI boot and the resulting mounts.
- M61b: for a pre-existing Linux/GRUB test installation, record the Linux boot disk and protected partitions, the EFI System Partition and GRUB boot path, and the default menu entry. Use those records to verify that a non-destructive Gultall installation preserves the existing Linux boot path.
- M61a: carry these selection and identity requirements into the graphical installer; obtain the current partition map at installation time. Verify separate-device and same-device layouts, user credentials/settings and boot selection through the actual installer.

## M38a, M46a and M56a: CPU and memory

**Evidence:** [CPU](../qualification/evidence/thinkpad-hardware/cpu.txt) reports 20 cores / 28 logical CPUs and one NUMA node; [memory](../qualification/evidence/thinkpad-hardware/memory.txt) reports approximately 31 GiB usable RAM. This is not a uniform two-threads-per-core topology despite the summary's maximum thread count.

**Open questions / qualification:** M38a must validate per-CPU topology/accounting and utilization on the actual online population rather than infer topology from a single multiplier. M46a should exercise cross-CPU permission/TLB synchronization and loader teardown on the physical population, alongside small QEMU cases. M56a must define affinity/accounting/authority behavior across the real topology and review peripheral DMA separately. Exact per-core type/topology data and suitable physical stress fixtures remain to be selected; hardware-aware scheduling optimization is not implicitly added to these milestones.

## M43c: timezone settings

**Evidence:** [clock policy](../qualification/evidence/thinkpad-hardware/clock-policy.txt) shows Linux America/Boise with UTC RTC storage; captured UTC and RTC agree. Gultall's initial policy remains America/Denver. The two locations agree for the currently supported modern dates under current rules, but have distinct historical zone identities.

**Open questions / qualification:** See the [M43c timezone configuration and database contract](M43c-IMPLEMENTATION.md). Verify changing system timezone affects presentation only and survives reboot without shifting RTC/UTC; keep it separate from per-user preferences. M61a reuses this mechanism for installer-selected timezone and date/time entry.

## M43d: SMBIOS hardware identification

Collect the raw Fedora values from `/sys/class/dmi/id/` for `chassis_type`, `sys_vendor`, `product_name`, `product_version`, `product_sku`, `bios_vendor`, `bios_version` and `bios_date` on the designated ThinkPad. Compare them with Gultall's `/sys/hardware` from the same firmware revision. Check the displayed model in both System and `fetch` separately because Fedora can apply vendor-specific display rules.

## M51a–M51b USB networking

**Evidence:** [PCI](../qualification/evidence/thinkpad-hardware/pci.txt) shows Intel AX211 Wi-Fi through CNVi `8086:7a70`; [USB](../qualification/evidence/thinkpad-hardware/usb.txt) shows AX211 Bluetooth `8087:0033`. No wired Ethernet controller or USB Ethernet adapter appears in the capture.

Founder-supplied Linux USB trees show `rndis_host` on the Razr 2024 and `cdc_ncm` on the Pixel 10 Pro XL’s communications and data interfaces. Both enumerated at 480 Mbit/s. These captures establish driver binding. M51a records the Razr Linux baseline and M51b records the Pixel baseline, including identities, handset builds, traffic and reconnection behavior on the designated ThinkPad. M52c checks reachability from a separate Linux client on each handset’s hotspot.

M51a qualifies the Razr and M51b qualifies the Pixel, first with USB passthrough in QEMU and then on the ThinkPad. A separate founder-supplied tree shows an `r8152` interface behind a USB hub. Its adapter identity and availability on the designated ThinkPad remain to be confirmed. Follow up on [wired Ethernet](../qualification/debt/NET-001.md) and [native AX211 Wi-Fi](../qualification/debt/NET-002.md) separately. Bluetooth remains deferred.

## M44: battery and AC

**Evidence:** [Kernel excerpts](../qualification/evidence/thinkpad-hardware/kernel-log-excerpts.txt) show ACPI `BAT0`, AC adapter online, and EC command/data ports `0x66`/`0x62`, GPE `0x6e`. Linux also loads ThinkPad battery extensions. ECDT and AML tables are present in the original archive.

**Open questions / qualification:** Inspect actual battery/status/control methods and notification paths, EC transaction serialization and GPE handling. Which standard methods suffice, and are vendor methods needed? Capture battery units/capacity/status and real AC transitions; verify correct percentage, low-charge reporting and operation on battery. Charging remains firmware-managed. Suspend/hibernation and custom charging policy are not required by this evidence.

**Lid and backlight.** The founder's Fedora trace showed
`KEY_BRIGHTNESSDOWN` (224) and `KEY_BRIGHTNESSUP` (225) on Video Bus.
The internal `eDP-1` on the Intel DG2 at `03:00.0` reported a raw
`intel_backlight` provider with maximum 800. Gultall probes the
firmware-initialized PWM handoff and uses ACPI Video Bus and `_LID`
notifications. Observe the backlight itself, watch for duplicate steps,
and check that the selected brightness returns after reopening.
[ThinkPad input inventory](../qualification/evidence/thinkpad-hardware/input-devices.txt) ·
[M44 panel contract and checks](M44-IMPLEMENTATION.md#internal-display)

### M44b: Power preferences

On the designated P16 Gen 2, open **Control Panel → Power** and toggle
the battery percentage. Unplug and reconnect AC in both states. Verify
the gauge and plug still track the power source and charge.

Drag the brightness slider and press each Fn brightness key while the
applet stays open. Check that both affect the same panel and the slider
tracks keypresses. Select a fixed level, change the live level with the
keys, then sign out and back in to verify restoration of the fixed level.
Switch to Remember last level and repeat with a different live level.

Leave an unsaved edit open and start a background job that records its
progress. With Lock on lid close enabled, close and reopen the lid,
check that brightness returns and authenticate. Repeat with the
preference disabled and the desktop unlocked, then disabled with the
session manually locked. Repeat while already locked with the preference
enabled. Verify the edit and job survive, and confirm the saved settings
after reboot. [M44b milestone](../milestones/44/44b.md)

## M54b: audio

**Evidence:** [PCI inventory](../qualification/evidence/thinkpad-hardware/pci.txt) and [kernel excerpts](../qualification/evidence/thinkpad-hardware/kernel-log-excerpts.txt) identify PCH audio `8086:7a50` with Realtek ALC287, Linux SOF DSP firmware `intel/sof/sof-rpl-s.ri` and topology `intel/sof-tplg/sof-hda-generic-2ch.tplg`. Linux detects two digital microphones and chooses the SOF path. Its codec configuration reports speaker pin `0x17` and headphone pin `0x21`. Separate DG2 audio `8086:4f92` serves HDMI/DP.

**Open questions / qualification:** Investigate before committing to a minimal HDA-only implementation: can speakers/headphones operate through an HDA-only path, or do they require DSP firmware/topology, codec fixups or amplifier control? Obtain full codec/widget routing and relevant ACPI/NHLT details, establish firmware licensing/distribution requirements if used, and test jack routing and volume. Linux's selected DSP path does not prove it is mandatory for output-only Gultall. HDMI/DP output alone cannot satisfy built-in speaker/headphone acceptance. M54b requires capture from the selected USB audio device. Built-in
microphone capture remains outside this qualification.
Record the USB headset or adapter, VID:PID, Audio Class revision, stream
formats, physical port and the Linux driver used as a reference.

## M58b, M60 and M61: boot and recovery

**Evidence:** [Boot mode](../qualification/evidence/thinkpad-hardware/boot-mode.txt) is UEFI and [Secure Boot](../qualification/evidence/thinkpad-hardware/secure-boot.txt) is disabled. Two NVMe controllers and multiple USB host controllers are present.

**Open questions / qualification:** M58b must define physical slot selection, trial-success state, failed-boot recovery and preservation of unrelated boot entries/data. M60 must verify boot from the selected removable device without installing to internal disks, with the required physical desktop/input stack. M61a must establish installed boot entry/fallback behavior and verify independence from installation media. The capture does not provide boot-variable contents, the current partition map or signed-boot support; Secure Boot disabled is the observed baseline, not proof of support for every firmware setting.

## M62: release qualification

Use the exact recorded target and the supported firmware configuration, recording any changes since capture. Carry forward the M20 dual-pointer requirement, M19 TrueType Terminal, chosen USB/NVMe targets, USB tethering qualified in M51a and M51b, battery/AC behavior, and built-in speaker/headphone output. Validate the combined workflow, failure recovery and remaining documented limitations. A collection of Linux driver bindings or isolated Gultall demonstrations cannot substitute for the clean-install release workflow.

The capture also contains a camera, USB smartcard reader, a vendor-specific USB device, Bluetooth and Thunderbolt infrastructure. Their presence alone adds no acceptance requirement; no new milestone is inferred for them here.

## M14 implementation and physical test status

The M14 branch implements FADT 8042-present discovery, MADT IOAPIC IRQ1 routing,
translated set-2 decoding through the existing input/seat API, and a shared ACPI
PM timer backend. No Linux observation has been promoted to Gultall qualification.
The founder confirmed US layout and default Fn/Ctrl configuration for testing.
The [implementation contracts](M14-IMPLEMENTATION.md) resolve the software policy
questions; [physical instructions](M14-HARDWARE-TEST.md) specify boot, echo, shell,
environments/PATH, startup failure and clock-rate/UTC/local-time checks. Physical
results and any target-specific corrections remain pending.


The first physical M14 R2 boot reached the shell with all 28 CPUs online but no
keyboard: the FADT clears its 8042 bit despite the static DSDT KBD _CID PNP0303
and _CRS at 0x60/0x64 IRQ1. The exact Lenovo FADT identity/revision now has a
narrow boot-discovery compatibility quirk, backed by the captured table fixture.
The [physical R2 record](../qualification/evidence/m14/physical/README.md) retains
the failing photo; this partial boot does not satisfy keyboard/clock acceptance.
