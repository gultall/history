# DEVICE-004 — Show USB topology under each controller in System Properties

**Open. Suggested milestone [M47d](../../milestones/47/47d.md).** This is
a desktop view refinement using the USB topology already published by the
kernel.

System Properties shows USB controllers and USB devices as separate
categories, which obscures which controller and hub serve each device.
Use one USB tree with controller nodes. Place directly attached devices
under their controller and nest downstream hubs and devices by port.
[Founder notes](../evidence/m45e/amd-ac-retest/notes.txt) · [Hardware view](../../payloads/system_properties/hardware.rs#L11)

## Closure criteria

- With two controllers and nested hubs, verify each device appears once
  under the correct controller and port. Distinguish identical port paths
  on different controllers and keep controllers with no attached devices
  visible.
- Verify expansion, collapse, and keyboard navigation. On hot-plug and
  removal, refresh the affected branch and preserve selection and expansion
  on branches that are still present.
- If topology data is incomplete, keep the discovered device visible
  without implying an unverified parent relationship.
