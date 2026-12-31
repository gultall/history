# Gultall /sys access policy

Every logged-in user can read every report through the native file API.
The kernel supplies all content. Even Administrator and the machine owner
cannot write reports. Process names depend on viewer identity.

## Scope and enforcement

Boot mounts the kernel's [report filesystem](../kernel/src/system_reports.rs)
over an empty ext4 directory. The tables cover all registration paths,
including disk hotplug. A pattern applies to every matching instance.
The exact names and counts depend on the machine.

- Ordinary reports have no additional login check in the reader. This
  policy describes access for logged-in users.
- The [mount is read-only](../kernel/src/node.rs#L78). The [device open path](../kernel/src/device.rs#L227)
  accepts only READ and METADATA. Metadata alone creates no stream and
  triggers no capture. The native [file open path](../kernel/src/filesystem.rs#L2667)
  rejects writes and truncation. Requesting CONTROL on a report is also denied.
- Keep `/sys`, `acpi`, `cpu`, `disk`, each disk directory and `pci` listable
  and traversable by all. Reserve creation, replacement, removal and renaming
  for the kernel so users can trust the origin of reports. The mounted
  [backend has no native file ACLs](../kernel/src/vfs.rs#L1528).
  Changing the underlying image directory's mode would not set report policy.

## Standard image

Paths are relative to `/sys/`. The last column explains what users can
learn and why no user should write the file.

| File | Read | Rationale |
| --- | --- | --- |
| `summary` | All | Memory totals and OS identity support resource monitoring. Only the allocator and boot state determine these values. |
| `hardware` | All | Chassis, product and firmware fields support diagnostics. Keep serial numbers and machine UUIDs out of this curated SMBIOS view. Firmware supplies the values. |
| `uptime_ns` | All | Elapsed boot time is useful to every session. It follows the monotonic clock. |
| `power` | All | Desktop clients need charge, AC, critical state, brightness and lid status. Brightness changes belong in the authorized panel interface. |
| `battery` | All | Charge history and remaining-time estimates need battery telemetry. The power worker owns samples and timestamps. |
| `cpu/summary` | All | Model, topology and utilization totals support monitoring. Users must not reset shared scheduler counters. |
| `cpu/core<id>` | All | Per-core grouping, capabilities and busy samples describe hardware and scheduler activity. Editing them would misrepresent load. |
| `cpu/ungrouped` | All | The same observations cover CPUs whose core grouping is unknown. Only kernel discovery can assign them. |
| `processes` | All, filtered | Keep resource usage visible and preserve name filtering and reader binding. Termination requires a separate authorization decision. |
| `crashes` | All | Queue, loss and storage-failure counts expose logging health. Keep fault history separate and prevent callers from clearing evidence of loss. |
| `disk/<id>/stats` | All | Geometry and aggregate I/O counters support monitoring without exposing disk contents. Drivers own the counters across readers. |
| `pci/<[segment:]bus:slot.function>` | All | Vendor, device and class identify hardware. The report carries no configuration writes. Only drivers should configure devices. |
| `usb` | All | Topology, device labels and transport help identify peripherals. Keep raw input and serial fields out. The USB stack owns enumeration. |
| `iommu` | All | DMA mode, reason and controller identities explain driver behavior without exposing translations. Changing isolation requires kernel authority. |
| `ioports` | All | Fixed and firmware-assigned port ranges and owners help diagnose device conflicts. Reading the inventory performs no port I/O. Drivers own reservations. |
| `interrupts` | All | Vectors, routes, target CPUs and mask status explain device placement. They contain no event payloads. Changing routing or masks could disrupt other users. |
| `iomem` | All | Physical ranges and their owners let users reconcile the boot map and driver reservations. The kernel alone records allocations. |
| `acpi/<table>` | All | Raw tables support firmware diagnosis. Readers can see physical pointers, identifiers and vendor-specific bytes. Preserve the original snapshots for binary comparison. |

The [process view](../kernel/src/process_observation.rs#L263) exposes per-PID
usage across accounts. Names are limited to the caller, the same active login
and effective account, and designated system services. Preserve the opening
PID and identity checks even for partially consumed streams. Shared statistics
can reveal activity patterns. Avoid adding arguments, paths or environment
data to this view.

The [platform reports](../kernel/src/system_reports/platform.rs) describe
resources recorded by drivers. This access grants no device I/O or memory mapping rights.
The same read policy covers every [ACPI](../kernel/src/acpi/export.rs)
signature, numbered duplicate and `TABLE-XXXXXXXX` fallback.

## Conditional files

Qualification builds omit `iommu` and disk stats. Alternate boot settings
and diagnostic builds may add these reports.

| File | Read | Rationale |
| --- | --- | --- |
| `m44c-power-profile` | All | Exposes requested boot flags when [enabled](../kernel/src/power_profile.rs#L83). Editing the snapshot cannot safely reconfigure live drivers. |
| `power-attribution` | All | The attribution build reports [package and GPU counters](../kernel/src/power_attribution.rs#L85), useful for energy diagnosis. Keep them machine-wide and prevent resets or register changes. |

USB HID capture and its two report files have been removed. Reading reports
must never arm or stop input recording.
