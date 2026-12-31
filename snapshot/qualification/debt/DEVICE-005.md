# DEVICE-005 — Support additional built-in trackpads

**Open. Filed during M45h.**

The built-in I²C trackpad path currently searches for two ELAN hardware
IDs. The Intel LPSS backend also requires a particular Lenovo subsystem
identity and a 400 kHz bus. A machine can reach the desktop with working
external pointing devices while the internal trackpad remains unavailable.
[ACPI trackpad discovery](../../kernel/acpica/osl.c) · [Controller binding](../../kernel/src/i2c_trackpad.rs)

## Closure criteria

- Bind additional supported HID-over-I²C devices using ACPI hardware or
  compatible IDs and validated serial-bus, interrupt, and GPIO resources.
  Establish controller ownership and scope any resource override to the
  affected device and firmware.
- On at least one physical laptop outside the two currently qualified
  ThinkPad configurations, verify pointer movement, clicks, dragging,
  scrolling where advertised, and normal seat registration.
- Retest the Intel and AMD ThinkPad trackpads and an external mouse.
  An unsupported or conflicting controller must leave other seat input
  available.
