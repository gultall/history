# POWER-003 · Follow up on ThinkPad awake-idle power

**Open · Unassigned.** Deferred from the former M45i milestone after
[M45h](../../milestones/45/45h.md) acceptance.

## Remaining lid-closed power gap

The P16 Gen 2 drew 32.05 W with the lid closed and the system awake
on the M44c combined build, versus 21.88 W in the same-machine Fedora
reference. The observed gap is about 10.17 W. The CPU packages differed
by about 2.63 W and the Arc packages by about 0.17 W, leaving about
7.37 W outside those measured differences. Starting charge and test
conditions differed, and each result came from one short run.
[Gultall captures](../evidence/m44c/combined-p16/README.md) ·
[Fedora reference](../evidence/m44c/fedora/README.md)

## USB selective suspend

On the physical P16, a suspend transition failed on USB root port 18
and the kernel retired the boot storage transport. App launches and
file opens then failed. The revised default keeps the USB port active.
The opt-in diagnostic adds transition logging and handles recoverable
endpoint rejections. QEMU passed USB 2 and USB 3 suspend and resume.
[USB diagnostics](../../docs/M44c-POWER-ATTRIBUTION.md#combined-power-image)

## PCIe ASPM control

Gultall retains and reports firmware ASPM settings. The P16's ACPI
`_OSC` method can write firmware state even during a query, and
the M44c AML runtime had no path for those writes.
[PCIe policy and ownership](../../docs/M44c-POWER-ATTRIBUTION.md#combined-power-image)

## Closure criteria

- Repeat and record the M44c lid-closed awake-idle comparison against
  Fedora on the designated ThinkPad under matched conditions. Attribute
  the remaining draw within the limits of the available counters.
- Reproduce or rule out the selective suspend failure on USB root port 18
  on the P16. Verify repeated idle and resume cycles with file I/O and
  orderly shutdown, and measure whether selective suspend reduces draw.
- Use the [M45e shared PCI and IOMMU ownership model](../../milestones/45/45e.md)
  to establish a validated firmware ownership handoff before changing
  PCIe link settings. Verify link behavior, device I/O and measured power
  impact for any policy change on the ThinkPad.
