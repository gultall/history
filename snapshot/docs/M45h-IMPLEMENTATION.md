# M45h runtime AML firmware operations

ACPICA initializes on the bootstrap processor. The namespace survives
independently of trackpad detection, EC binding and the presence of an S5
method. The `no-acpi-trackpad` boot-entry option skips trackpad discovery.
The boot owner and subsequent sleeping interpreter lock serialize AML,
EC transactions and notification callbacks. The SCI interrupt masks its
level route and wakes the worker. It does not enter ACPICA. At shutdown
the power worker closes runtime admission, takes ownership, stops the SCI,
retires native storage and evaluates a present `_PTS(5)` before asserting
the FADT sleep controls. The FADT and namespace supply the transition
registers and S5 type.

The EC uses checked ECDT resources and the corresponding `PNP0C09` device,
or a unique namespace controller with two one-byte `_CRS` I/O resources and
an integer `_GPE`. The EC handler connects through `_REG` and takes the
firmware Global Lock for transactions when `_GLK` requests it. ACPICA field
LockRules also use the FACS word and checked FADT signaling resources when
the firmware declares a FACS. The acquisition path polls the latched GBL_STS
with SCI masked and GBL_EN clear. A missing or invalid required lock fails
the operation. The test-only lock diagnostics do not select the runtime
hardware lock. The standard ACPI-enable command uses the checked FADT
command byte and port independently of the EC and trackpad.

The worker dispatches EC queries and unambiguous `_Exx` or `_Lxx` methods
on validated FADT System I/O GPE blocks. It acknowledges edge status
before the method and level status after it. A denied or failing GPE
stays masked individually. A source that repeatedly asserts more than
16 times in a one-second window is also masked. An EC transport timeout
disables only the EC source and switches it to polling. A late SCI can
arrive after its source has already been cleared. The worker retries one
unclaimed IRQ immediately. For the second and third in a one-second window
it keeps the shared route masked until a fresh sample at least 100 ms
later. The fourth unclaimed delivery in that window masks the shared
route for the rest of the boot. Timer wakes, handled events and EC timeout
isolation do not consume or reset this budget. The route stays masked
throughout AML evaluation.

Only the first retry and the transition to polling report the source
snapshot taken before EC service. `pm1_sts_en` contains hexadecimal
PM1a status and enable words from the validated pair, or `None`.
`fixed_button` indicates whether the fixed event is owned.
`gpe_active_lo_to_hi` gives four hexadecimal 64-bit masks of enabled,
asserted GPEs in ascending groups starting at 0, 64, 128 and 192.
The Intel [FADT](../qualification/evidence/thinkpad-hardware/p16_acpi/facp.dat)
sets PWR_BUTTON, and the DSDT routes a button notification through
`_Q28`. On fixup6 that notification delivered one button, followed by
PM1a status and enable both 0x0100 and empty GPE masks through fallback.
[Linux](https://github.com/torvalds/linux/blob/master/drivers/acpi/scan.c)
uses the FADT to select fixed buttons and
[ACPICA](https://github.com/torvalds/linux/blob/master/drivers/acpi/acpica/evevent.c)
disables fixed events during initialization and on unhandled dispatch.

Here the SCI worker isolates only the redundant fixed power button.
On a real IRQ with a validated PM1a pair, control-method button, ACPI
mode and both PWRBTN_STS and PWRBTN_EN asserted, the worker clears
only PWRBTN_EN in the enable word. After readback confirms isolation,
a write-one-to-clear acknowledgement retires PWRBTN_STS alone. No
synthetic key is emitted.
Only the first verified mask earns a diagnostic and avoids charging
the unclaimed budget. A stuck enable or repeated assertion still faces
the storm guard. Fixed-button systems retain their normal delivery.

A later button press can still latch status with interrupts disabled.
Fixup7 left PWRBTN_STS set after the first redundant assertion and
through S5 in a Q35 guest. On fixed systems with one validated PM1a
I/O pair, [native S5 entry](../kernel/src/platform_power.rs) now retires
pending WAK_STS and PWRBTN_STS after firmware preparation and immediately
before SLP_TYP. This follows the ordering in ACPICA
`AcpiHwLegacySleep` and `AcpiHwClearAcpiStatus` with a narrower
[status mask](../core/src/acpi/sleep.rs). No other fixed status, GPE
or enable bits are written by this step. AML access rules, reset and
hardware-reduced sleep are unchanged. Q35 cannot establish whether
the stale latch caused the reported Intel power-on after shutdown.

A failed AML method for a consumed EC query does not by itself disable
SCI. The worker periodically samples AC and battery even when no
notifications arrive.
Device-defined GPE blocks, EC `_GPE` packages and multiple concurrent EC
controllers remain outside this implementation.

## Runtime address spaces

Gultall follows the OS-owned interpreter, firmware-declared resource,
and worker-dispatched event model, honoring the founder's firmware trust
decision (`6bacc81f`): generic ACPI discovery and execution apply one
common firmware-driven resource and ownership policy across all machines
without per-machine OEM, BIOS-revision, DSDT-checksum, or command-value
gates. ACPICA initializes with `AcpiGbl_EnableInterpreterSlack = TRUE`
globally (matching Linux ACPICA's implicit-return compatibility mode).
Generic i8042 keyboard discovery uses the FADT boot-architecture flag
or standard PNPACPI `PNP0303`/`PNP030B` `_CRS` (`0x60`/`0x64`) resources.
Optional firmware debug-ring discovery inspects namespace `\MDBG`
(`ACPI_TYPE_METHOD`), `\DPTR`, and `\EPTR` (`ACPI_TYPE_INTEGER`)
independently of SSDT OEM table ID and S5 eligibility, mapping the 64 KiB
page-aligned ring only when it lies inside an explicit firmware reservation
(`kind == 1`); absence or rejection of the optional ring does not disable
S5, and only an actual unsupported access is refused. EC `_REG` connection
is best-effort and does not gate unrelated `_PTS`, `_PSR`, `_BIX`/`_BST`,
or `_LID` evaluations. `AMDI0030` GPIO controllers are discovered
independently at boot from their ACPI `_HID` and `_CRS` (with no literal
`\_SB.GPI0` path fallback) and share pin ownership with `i2c_trackpad`.

All FADT register consumers (`acpi_events`, `platform_power`, `pm_timer`,
`facs_lock`, `acpi_ec`) share `gultall_core::acpi::power::FadtRegisters`,
which decodes all 12 FADT register claims (`SMI_CMD`, `PM1a/b_EVT`,
`PM1a/b_CNT`, `PM2_CNT`, `PM_TMR`, `GPE0`, `GPE1`, `SLEEP_CONTROL`,
`SLEEP_STATUS`, `RESET_REG`), rejects legacy platform I/O ranges
(including `0x60..0x68`), rejects any overlapping register spans by
invalidating both conflicting claims, and rejects overlapping `GPE0`/`GPE1`
bit ranges before any affected source is armed or written while preserving
unrelated valid registers.

| Address space | Admitted runtime and committed S5 operations |
| --- | --- |
| System I/O | Read the checked FADT PM timer at its specified width. Discard POST/debug writes on ports `0x80`/`0x81` without issuing wide writes into adjacent ISA ports. Admit firmware-initiated vendor SMI commands written to the checked FADT `SMI_CMD` port (8-bit, non-zero, excluding FADT OSPM mode-control bytes at offsets `52, 53, 54, 55, 95` and any bound EC port). During committed S5 (`_PTS(5)`), admit `PM1a_STS + 1` reads, explicit `PEWS` (`0x40`) acknowledgement and Preserve stores of zero as described below. Native ACPI mode and fixed-event registers remain owned by the kernel. |
| System Memory | Checked pinned ACPI NVS (`kind == 3`) serves reads and writes for firmware-owned mailbox and state regions, with the FACS Global Lock span write-protected. Hardware-discovered mediations admit Intel Host Bridge `MCHBAR + 0x5000` Config-TDP/RAPL (`0x930..0x9b0`, `0xf3c..0xf60`), AMD MP1 BIOS-to-SMU mailbox (`0x03b10928`, `0x03b10978`, `0x03b10998..=0x03b109ac`) over `00:00.0` `0xb8`/`0xbc` under FACS Global Lock + `pci::with_config_access` with pending-command completion gating across reply clears, argument writes (`ARG0..=ARG5`), and command writes, `AMDI0030` GPIO controllers discovered by `_HID`/`_CRS` (permitting only non-owned pin-0 reads and low-8-bit debounce writes that preserve non-W1C upper control bits, refuse explicit W1C status acknowledgements, and construct outgoing register writes with both write-one-to-clear status bits—`INTERRUPT_STS` bit 28 and `WAKE_STS` bit 29—cleared to zero so pending interrupt/wake events are not acknowledged; refusing owned input pins, other pins, `MASTER`, and upper control mutations), AMD FCH `0xfed8_0000..0xfed8_1000` reads and field-checked S5 byte updates at wake/sleep offsets (`0x288`, `0x2b0`, `0x3bb`), `INTC1085`/`INTC1056` GPIO `_CRS` reads, [mediated runtime GPP_D output](M45h-INTEL-GPIO.md) and S5 writes (no literal `\_SB.GPI0` path fallback), and validated optional `\MDBG`/`\DPTR`/`\EPTR` debug-ring buffers. Managed RAM and unowned MMIO are denied. |
| PCI configuration | Serialized conventional and extended reads through validated MCFG windows, with segment-zero legacy configuration fallback. Writes are refused at ordinary runtime; during committed S5 after storage retirement, generic segment-zero word `PMCSR` (`capability(1)` offset `+4`, power-state and `PME_Status` bits) writes are admitted on quiescent functions and bridges with Bus Master clear and no `Transactions Pending`. Non-zero PCI segment writes are denied. |
| GPIO | Generic `GeneralPurposeIO` operation regions have no runtime handler and route denials through the unified policy reporter. Native GPIO drivers retain ownership of their pins and interrupt routes. |
| Embedded Control | The bound EC handles byte writes and bounded byte or buffer reads in its one-byte address space. The owner retains the command/data ports, validates them against `FadtRegisters`, and serializes transfers with queries. |

An access must meet both ACPICA field geometry and the kernel register
policy. Every runtime and committed S5 refusal—including `AcpiOsReadMemory`
unmapped/RAM misses, protected FACS overlap, FADT OSPM mode-control SMI
bytes, non-zero PCI segment writes, and unbound `GeneralPurposeIO`/EC
accesses—routes through `gultall_aml_denied`, identifying the operation
or event, address space, direction, width, and policy reason with bounded
kernel logging (and emergency S5 console/serial logging when S5 is active).
The existing boot firmware discovery paths still own BSP-only setup
operations. Runtime batches normally have 250 ms; EC exchanges have 50 ms;
query methods have a one-second budget for firmware delays such as the
500 ms AC stabilization wait; S5 preparation has a 15-second budget.
Synchronous hardware instructions and SMM can outlast a software deadline.

Compared with Linux ACPICA (`hwvalid.c` + global `acpi_gbl_enable_interpreter_slack`)
and Windows `acpi.sys` operation regions, Gultall trusts firmware-owned
ACPI NVS and vendor `SMI_CMD` invocations on the checked FADT port while
continuing to enforce kernel ownership boundaries over managed RAM, FACS,
FADT OSPM mode-control commands, native PCI/GPIO/DMA devices, and legacy
platform I/O ports. [ACPI specification](https://uefi.org/specs/ACPI/6.5/) · [Linux ACPICA I/O validation](https://github.com/torvalds/linux/blob/master/drivers/acpi/acpica/hwvalid.c) · [Windows ACPI operation regions](https://learn.microsoft.com/windows-hardware/drivers/acpi/accessing-an-operation-region)

## S5 field ownership and firmware refusals

The [AMD DSDT](../qualification/evidence/m45e/amd-p16s/firmware/DSDT.dat)
calls `SPTS` from `_PTS(5)`. ACPICA issues byte operations for these
`AnyAcc` fields. While the interpreter owns committed S5, the hardware-
discovered FCH mapping admits `CLPS = 1` at offset 0x288 (bit 1),
`SLPS = 1` at 0x2b0 (bits 3:2) and the subsequent `PWDE = 1` at 0x3bb
(bit 6). Each requested byte must preserve every other live bit.
`PEWS = Zero` can echo unrelated write-one-to-clear events in the high
PM1a status byte. A zero PEWS field with only a subset of the other
current flags passes without a port write. Explicit 0x40 still acknowledges
only PEWS. The later CK17/CK19 bridge methods update PMCSR via two
byte transfers. Both pass through the PM capability and idle checks.
Split accesses must preserve D0 and all controls, with PME status
acknowledgement masked. The wider existing word contract stays in force.
[Field rules](../core/src/acpi/sleep.rs)

For `m27-s5-tests` on a hypervisor, `acpi-amd-fch-test` substitutes
a checked QEMU ivshmem BAR for FCH resource discovery. The normal
interpreter and access checks handle all fields. The guest regression
checks the entire emulated FCH page and an idle e1000e PMCSR, including
refusals for a wide store, unrelated bit change and PME control change.

```sh
GULTALL_M27_S5_TESTS=1 just build-system
python3 tools/qualify_m45h_fch.py --image build/gultall-system.img \
    --output build/m45h-fch --iasl iasl --accel kvm
just build-system
```

On Intel, `_Q75` selects the DPR output through `DPRS`, distinct from
`_Q3C`. Captured group 17, pad 19 maps to offset 0x830 in the last
GPI0 community. The [Intel GPIO mediator](M45h-INTEL-GPIO.md) requires
the full firmware resource layout and a live ACPI-owned GPIO pad with
no interrupt route. `PINP.ON` and `PINP.OFF` read and write all of
PADCFG0 through `GPC0` and `SPC0`. Only TXDIS may change, subject
to PADCFGLOCK. The separate latch operation checks PADCFGLOCKTX.
Actual pad ownership must be checked on hardware.
On AMD, `_Q4F` reaches `UBTC.NTFY` in SSDT3. The EC command region
SUSC starts at 0xfeec2100, outside the UBTC resource at 0x74ee5000.
The [private mailbox](M45h-UBTC.md) lacks an established owner.
Access remains denied while supported services continue.
The bounded SystemMemory refusal log now includes a controller-relative
offset when known and otherwise a page offset. This supports correlation
without disclosing physical page numbers or register contents.

## Retained narrowly scoped quirks

Only four narrowly scoped quirks remain, none of which use DSDT/SSDT
CRC32C fingerprints or gate generic ACPI discovery, EC binding, or S5:

1. **ThinkPad P16 Gen 2 panel brightness fallback (`TP_N3T_PANEL_QUIRK`):**
   Matched only on ECDT `LENOVO` / `TP-N3T  ` when the native DG2 panel
   driver is active; if `_Q14` or `_Q15` completes without issuing an ACPI
   `Notify(0x86/0x87)`, dispatches the brightness step directly.
2. **Intel Maple Ridge Thunderbolt S5 mailbox (`8086:1136`):**
   During committed S5 with Bus Master clear and no pending transactions,
   admits 32-bit config writes to `0x548..0x550` on PCI `8086:1136`.
3. **VMware 440BX S5 `CRST` bit:**
   When VMware is detected at boot (`pci::vmware()`, cached before CPU
   publication) with host bridge `7190:8086`, admits setting bit 16 (`CRST`)
   in 32-bit register `0x78` during S5.
4. **VirtualBox S5 diagnostic ports (`0x3000..0x3004`):**
   When VirtualBox is detected at boot (`pci::virtualbox()`, cached before
   CPU publication), discards `DBG0` (`DHE1`/`DCHR`) writes to
   `0x3000..0x3004` during S5.

## Captured ThinkPad paths

The EC worker logs the first four replies per query byte before AML
dispatch. For example, `ACPI EC received query=0x3c (1/4)` records a
returned byte together with the IRQ and EC GPE flags for that service
pass and the transport status. An idle poll stays silent. A zero reply
has its own count and triggers no method. The trace limit never limits
dispatch. An absent optional handler is harmless, while a missing name
inside an existing handler now propagates its ACPICA error.

- **Intel ThinkPad P16 Gen 2 (`_Q3C` lap mode):** The captured DSDT reads
  `CQLS` in `_Q3C` and passes `0x001F1001` or `0x000F1001` to `DYTC`.
  `DYTC` updates `\VCQL` and calls `SCPF`, which invokes `FLPF` (writing
  the ACPI NVS mailbox and ringing FADT `SMI_CMD = 0xb2`) and, when no
  Intel DTT driver is present (`DPTE == 0`), updates Config-TDP/RAPL
  registers (`PPL1`/`PL1E`/`PL1S`) in `MCHBAR + 0x5000` (`ssdt3.dsl`
  `CtdpB`). The captured `\VCQL` is a one-bit field inside the MNVS
  operation region. ACPICA exposes the node as a region field and its
  evaluated value as an integer. After a successful query the interpreter
  evaluates that field through the usual resource policy. It also accepts
  integer nodes and never invokes an unrelated method for this diagnostic.
  The kernel logs `ACPI _Q3C: lap mode={0|1}` or, once per boot,
  `ACPI _Q3C completed without observable VCQL state` if no valid value
  can be read. Fedora's `thinkpad_acpi` driver queries `DYTC` to
  expose `dytc_lapmode`, and Lenovo's Windows documentation describes
  Intelligent Cooling and its firmware-controlled lap setting.
  [Intel capture](../qualification/evidence/thinkpad-hardware/p16_acpi) · [Linux ThinkPad lap-mode implementation](https://git.zx2c4.com/linux-dev/commit/?id=acf7f4a59114471c3964f118564fe8e7a6f34bb8) · [Lenovo P16 Gen 2 Intelligent Cooling](https://download.lenovo.com/pccbbs/pubs/p16_gen2/ug/html_fr/fr/Intelligent_cooling_fr.html)
- **AMD ThinkPad P16s Gen 4 power button.** The FADT assigns the button
  to a control method. In the [AMD capture](../qualification/evidence/m45e/amd-p16s/firmware),
  `APBM == 1` exposes `PNP0C0C` and adds pin 0 to SSDT22's `_AEI`.
  `_EVT(0)` reads EC `HWAK` and may suppress the notification. The worker
  reports a key only when the method succeeds and the subscribed button
  receives `Notify(0x80)`. The first four dispatches log the result.
  Registration requires a unique `AMDI0030` controller, matching registered
  `_CRS` window and one self-referencing pin-0 rising-edge interrupt with
  exclusive ownership, wake capability, default pull and nonzero debounce.
  An `_E00` handler takes precedence and prevents this `_EVT` binding.
  The worker samples only input level bit 16, leaving the shared trackpad
  parent IRQ, status bits and AML debounce mediation untouched. As in
  [Linux's AMD GPIO read path](https://github.com/torvalds/linux/blob/master/drivers/pinctrl/pinctrl-amd.c#L96-L106),
  reading the level is independent of interrupt enable and mask settings.
  Gultall polls the declared input and does not request a GPIO IRQ.
  Each sample checks for a matching controller, a native pin claim,
  an unreadable register and output mode. A refusal identifies the
  failed check. Discovery reports the two interrupt settings and initial
  level. The first four raw transitions are logged before debounce.
  The sampling interval
  is 25 ms when idle. Both edges require the descriptor's debounce period
  (50 ms here). An initially high level does not trigger an event. On
  idle-high hardware, release provides the rising edge. Short pulses or
  pulses entirely within another AML transaction can be missed. This path
  provides runtime input only and does not arm wake from sleep.
- **AMD ThinkPad P16s Gen 4 (`_Q27`, `_Q26`, `_PSR`):** Both `_Q27` and
  `_Q26` send `SCMS(0x12)` via ACPI NVS + FADT `SMI_CMD = 0xb0`, wait
  500 ms, and emit `Notify(AC, 0x80)` (logged to `klog::public!`). `_Q26`
  also calls `DYTC(0x000FA001)` -> `SCPF` -> `FLPF` (SMI), `SSTT` ->
  `ALIB(0x0C)` -> `A018` (multi-packet AMD MP1 SMU mailbox under the
  FACS Global Lock), and `DEBN()` (low-8-bit debounce update on `AMDI0030`
  pin 0 at `0xFED81500`). `_PSR` uses the same hardware-discovered MP1
  SMU mailbox over `00:00.0` `0xb8`/`0xbc` without table fingerprints.
  [AMD firmware capture](../qualification/evidence/m45e/amd-p16s/firmware) · [M45e polling baseline](../qualification/evidence/m45e/amd-ac-retest/README.md)

## Qualification

```sh
just build-system
python3 tools/qualify_m45h_runtime.py --image build/gultall-system.img \
    --output build/m45h-runtime --iasl iasl --accel kvm --check-enable
python3 tools/qualify_m45h_sci.py --image build/gultall-system.img \
    --output build/m45h-sci --iasl iasl --accel kvm
python3 tools/qualify_m45h_button.py --image build/gultall-system.img \
    --output build/m45h-button --iasl iasl --accel kvm
python3 tools/qualify_m45h_vcql.py --image build/gultall-system.img \
    --output build/m45h-vcql --iasl iasl --accel kvm
```

The SCI test pulses the Q35 line without PM status after a button press,
verifies another button, releases a transient level during the retry
period and finally holds the line to check bounded fallback. A second
guest delivers two EC `_Q28` button notifications around a redundant
fixed assertion. It checks that the redundant status clears and RTC_EN
survives isolation, then holds the line with unclaimed GPE 193 and
verifies bounded fallback. The fixture then latches another press while
paused and restores the mask. The pending bit must survive until S5
and clear at shutdown without consuming pending timer status.
The GPIO button guest starts with a high input and applies three rising
edges. Firmware ignores the first and sends two notifications. The test
checks delivery and compares the GPIO register window after each
transition with interrupts disabled, enabled and masked, or enabled
and unmasked. The memory fixture models register contents only.
Separate guests reject a foreign resource source and an output pin.
Pass `--lock-image` with a separate `GULTALL_M27_S5_TESTS=1` build
to retain an ELAN claim after the emulated I2C probe fails. The button
must still work with pin 8 claimed and must refuse a pin 0 conflict.
The VCQL test uses two scratch ports to emulate six alternating EC
transitions. It checks receipt ordering and suppression, both NVS field
values and an empty reply. It then withholds the next reply and checks
that a fixed button still works.
These fixtures exercise dispatch and observation. The physical test
establishes the machine's actual sensor and thermal behavior.

The runtime suite (`tools/qualify_m45h_runtime.py`) exercises unfamiliar
OEM and machine identities with trackpad discovery disabled and enabled:
1. **Allowed Q35 (`NIMBUS`/`ODDFW123`) & `ADebTabl` invariance (`FOREST`/`ADebTabl`):**
   legacy-to-ACPI mode enable via FADT `SMI_CMD=0xb2` (`--check-enable`),
   splash, `/sys/summary`, `fetch`, AC sampling without an EC, writable
   ACPI NVS + vendor SMI `0x42` in `_PSR` and `_PTS(5)`, Global Lock timer
   read, isolated denied Q35 memory-hotplug GPE (`_E03`), fixed
   power-button SCI delivery, and committed S5 shutdown—including under
   OEM table ID `ADebTabl` with an unreserved optional debug ring unused
   by `_PTS`.
2. **Allowed i440FX (`PINERY`/`FIRTEST9`):** the same common policy on a
   second unfamiliar platform with no EC and no MCFG/ECAM (`PM_TMR=0xb008`).
3. **Denied runtime & S5 policy + EC `_REG` independence:** FADT `SMI_CMD`
   patched to `0xb0` with a mismatched `LENOVO`/`TP-R2X  ` ECDT and an
   `EC0._REG` that fails on a disallowed port write, verifying unrelated
   `_PSR` and `_PTS` still execute, bounded `ACPI runtime rejected`
   diagnostics for `AcpiOsReadMemory` RAM read, FACS write protection,
   FADT `ACPI_DISABLE` (`0xa1`) on `SMI_CMD`, non-`SMI_CMD` port `0xb2`
   write (verified untouched via QTest), non-zero PCI segment write,
   out-of-scope VirtualBox `0x3000`, VMware `0x78`, and Maple Ridge `0x548`
   writes on QEMU, and committed S5 port `0x61` denial (verified untouched
   via QTest).
4. **Overlapping FADT register rejection:** FADT `PM1a_CNT_BLK` patched to
   `0x602` overlapping `PM1a_EVT_BLK` (`0x600..0x604`), verifying `S5=false`,
   SCI and FACS Global Lock disabled, while unrelated `PM_TMR` (`0x608`),
   `_PSR`, `/sys/summary`, and `RESET_REG` (`0xcf9`) reboot remain functional.
5. **`AMDI0030` GPIO discovery & shared pin ownership:** identical `GPIO`
   and `GPI0` behavior without input binding (`no-acpi-trackpad`), after
   failed trackpad probe rollback, and with active input pin binding on
   pin 8 (allowing pin-0 `DEBN` low-8-bit debounce while denying owned
   pin 8) and pin 0 (denying owned pin 0 and leaving its pending status
   untouched), verifying each write-one-to-clear pending condition alone
   (`0x10010000`, `0x20010000`), together (`0x30010000`), and clear
   (`0x00010000`) for outgoing word `0x0001005F` and preserved W1C status,
   plus S5 refusal of non-pin-0 writes and refusal of path-only `\_SB.GPI0`
   with `_HID = "PNP0C02"`.
   `tools/qualify_m45h_hypervisors.py` also drives guest-initiated S5
   shutdown on VirtualBox and VMware Workstation, exercising both
   hypervisor S5 quirks end-to-end.

## VirtIO DMA on other virtual chipsets

The modern PCI block, filesystem, input, and graphics drivers use a
shared transport check before publishing their queues. In a virtual
machine, a function that offers `VERSION_1` without `ACCESS_PLATFORM`
uses guest-physical addresses. The driver checks that bus mastering is
disabled during negotiation, selects its supported device features,
and confirms `FEATURES_OK`. The queue owner retains its DMA pages
through completion or acknowledged reset. Block recovery negotiates
again before restoring its rings.

This policy applies to each VirtIO function independently of the
emulated host bridge and of any remapping used by native devices. It
replaces the previous Q35 check in block and filesystem attachment.
Physical VirtIO devices and configurations that offer `ACCESS_PLATFORM`
need a platform DMA backend for these drivers. Modern PCI devices
continue to use the existing MSI-X or queue-polling paths.

```sh
python3 tools/qualify_m45h_virtio.py build/gultall-system.img \
    build/m45h-virtio --accel kvm
```

The fixture boots the same image on i440FX and Q35, checks persistent
VirtIO block I/O across a cold boot, and exercises S5. An i440FX disk
with `ACCESS_PLATFORM` offered exercises the unsupported DMA-mode
diagnostic before a queue can be exposed. Pass `--virtiofsd` with the
daemon path to check reads from and writes to a host share on i440FX.

## CPU, PCI and power discovery

The loader uses the architectural Local APIC address. The kernel checks the xAPIC address
against the MADT, including an address override, and starts the enabled
processors listed in that table. Sparse IDs and x2APIC IDs are supported.
Device interrupts still need a discovered APIC ID below 255 because the
kernel does not use interrupt remapping for those routes. The temporary
mapping page provides slots for up to 256 online processors.

The kernel validates MCFG allocation ranges and maps each usable ECAM
window. PCI inventory and ACPICA reads identify the segment as well as
the bus, slot, and function. The legacy PCI configuration mechanism
remains available for segment-zero buses without ECAM. Native DMA driver
attachment remains limited to segment zero. PCI resource assignment from
root-bridge `_CRS` and segment-aware native DMA ownership are separate
work.

Reset uses the FADT reset register and value. S5 uses the namespace sleep
type and firmware-declared fixed or hardware-reduced sleep controls.
These transition registers support ACPI System I/O and System Memory. Both
paths retain the existing service and storage retirement ordering. Reset
requires a supported firmware declaration.

```sh
python3 tools/qualify_m45h_hypervisors.py build/gultall-system.img build/m45h-platforms
python3 tools/qualify_m45h_hypervisors.py build/gultall-system.img build/m45h-discovery \
    --platform x2apic --platform pcie
python3 tools/qualify_m45h_power.py --image build/gultall-system.img --output build/m45h-power
```

The discovery fixtures exercise two CPUs at APIC IDs 0 and 256 and a
system disk behind an additional PCIe root bus. The power fixture
verifies the register writes using shared emulated MMIO. The standard
QEMU guests verify full power transitions using the effective firmware
registers and QMP.

## Remaining physical qualification

On fixup8 AMD AC notifications, battery state, persistent storage and
shutdown passed. Button discovery rejected pin 0 before sampling.
On fixup9 press and release the button once at the desktop, dismiss
any resulting dialog and save one full `dmesg`. Check pin discovery,
sampled levels, firmware notification and single button delivery.

Intel fixup6 rejected the first byte of the `_Q75` pad update on two
boots. Fixup7 rejected its second byte at 0x831. Fixup8 validates
the entire request before a store. Fedora reported zero throughout
its 36-second sample. On fixup8 briefly press the button
before the desk to lap to desk trial so a later EC event can demonstrate
continued interrupt delivery. Keep AC unchanged and save one full
`dmesg`. Record placement times and AC conditions for comparison. Check
`_Q75` separately from `_Q3C` lap entry and exit. The milestone remains open.
No syscall or userspace wrapper contract changed.
