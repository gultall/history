# M45h Intel GPIO transmit control

The [P16 Gen 2 DSDT](../qualification/evidence/thinkpad-hardware/p16_acpi/dsdt.dat)
routes a DPR state change through `_Q75`, `DPRS` and `PINP.ON` or
`PINP.OFF`. `DPR1` selects group 17 pad 19 with polarity zero. The last
community's pad array starts at 0x700 with a 16-byte stride, placing
PADCFG0 at 0x830. `GPC0` reads this register and `SPC0` writes a 32-bit
`AnyAcc`, `Preserve` field. ON clears bit 8 (TXDIS) to enable the
driver. OFF sets it. The separate `PIN` resource uses `SGOV` to write
the latch. Neither operation establishes a `_Q3C` thermal transition.

ACPICA normally splits this field into byte accesses. Fixup6 rejected
the first byte at 0x830 with the driver disabled. Fixup7 accepted the
unchanged low byte but rejected 0x831. Permitting a second independent
byte store would leave a partial update possible if a later byte failed.

## Supported operation

The [namespace walk](../kernel/acpica/osl.c) recognizes the two Alder
Lake-S controller IDs INTC1056 and INTC1085 and requires their complete
five-window layout. The 64 KiB aligned PCR resources descend from
community zero in order 0, 1, 3, 4, 5. Only the read-write community 5
window registered without overlap is eligible. This follows the
[controller identifiers and group layout](https://github.com/torvalds/linux/blob/master/drivers/pinctrl/intel/pinctrl-alderlake.c#L724-L748)
and [register offsets](https://github.com/torvalds/linux/blob/master/drivers/pinctrl/intel/pinctrl-alderlake.c#L21-L25).
The firmware table supplies the addresses. No namespace path, method
name, machine ID or single pad number grants access.

The [mediator](../kernel/src/aml_resources/intel_gpio.rs) accepts a
runtime PADCFG0 update for a GPP_D pad in GPIO mode. It
requires the live PADBAR to match the group layout, and excludes the
loopback and JTAG pads. It checks host pad ownership, ACPI software
ownership, the applicable lock, GPIO mode, interrupt
routing and the native interrupt enable. See the Intel driver
[ownership and locks](https://github.com/torvalds/linux/blob/master/drivers/pinctrl/intel/pinctrl-intel.c#L180-L282)
and [pad control definitions](https://github.com/torvalds/linux/blob/master/drivers/pinctrl/intel/pinctrl-intel.c#L45-L75).

The [field integration](../kernel/acpica/adls_field.h) resolves the
SystemMemory region before ACPICA splits a multi-byte access. For an
aligned 32-bit `AnyAcc`, `Preserve` field at a registered physical pad,
it selects a single dword datum on a local copy of the field descriptor.
Normal region bounds and handler dispatch apply. Other multi-byte
stores starting there fail before byte zero. This choice grants no
access on its own.

The [register owner](../kernel/src/aml_resources/intel_gpio.rs) reads
an aligned dword and compares the entire requested datum with live
state. The permitted differences and corresponding locks are

| AML operation | Allowed change | Lock |
| --- | --- | --- |
| `GPC0` / `SPC0` full register | Bit 8, TXDIS | PADCFGLOCK |
| `SGOV` low byte | Bit 0, TXSTATE | PADCFGLOCKTX |

A combined change fails before any store. A matching request requires
ownership, GPIO mode and interrupt checks but can complete without a
store even when locked. For a transition, the mapping lock covers live
checks, the single aligned volatile update and readback of the changed
bit. A mismatch fails the operation. TXDIS can change whether the pad
drives its existing latch value. RXDIS, pin mux, ownership and routing
remain unchanged. The latch may be preloaded while transmission is
disabled, as in [Linux's GPIO output setup](https://github.com/torvalds/linux/blob/master/drivers/pinctrl/intel/pinctrl-intel.c#L977-L1044).
S5 behavior is separate. A future native Intel GPIO owner must coordinate
claims under the same lock and exclude ACPI-managed pads.

The bounded rejection log identifies the first failed check alongside
the operation, access direction, width and resource offset.
A community registration failure points to the controller layout or
window selection. PADBAR or PAD_OWN can fail on the Preserve read.
HOSTSW_OWN, interrupt, mode, Preserve, lock and readback refusals
occur on the store. No register contents are logged.

## Verification

Run `python3 tools/qualify_m45h_adls.py --image IMAGE --output DIRECTORY --iasl iasl --accel kvm`.
The test uses the production guest with the trackpad probe disabled and
a shared emulated GPIO window. A test AC adapter calls the PINP methods
with dynamic GPC0/SPC0 fields or exercises the separate latch path.
It reflects the result in `/sys/power`. The gate cases cover ON and OFF,
both lock classes, a locked no-op, combined or upper-bit mutations,
explicit byte splitting and ownership, function and IRQ conflicts.
Qualification also checks
both output levels, both IDs, malformed or read-only resources,
non-host and native ownership, locked or interrupt-enabled pads,
alternate functions, bad PADBAR, unrelated bits and loopback exclusion.
The disabled-driver cases set and clear the latch with RX enabled,
preload with RX disabled, and recheck software ownership, function,
lock and both interrupt exclusions. A locked output already at the
requested level must succeed unchanged while a native-owned output at
that level must fail.
Each denial must report its expected check, direction and offset.
The test compares the entire BAR, delivers a power button and requires
guest shutdown. The physical pad's live configuration remains a hardware
check. The test does not establish lap mode.
