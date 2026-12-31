# First Ponderosa live USB boot on the AMD ThinkPad

The founder photographed the boot console of the firmware desktop image with
SHA-256 `15faee1715583b056dde7942f2a43e26a10b1a49879565ef2ba0a95c5d7b4160`.
The system reached the kernel using the firmware framebuffer and started all
24 processors. Root mount failed after native storage activation stopped at
the PCI DMA handoff.

```text
PCI DMA: unaccounted bus master 000200 id=0x15081022
PCI DMA: native storage activation failed: Unsupported
```

`000200` is the kernel's PCI configuration address for `0000:00:00.2`.
The [PCI inventory](pci.txt) and [IVRS](firmware/IVRS.dat) identify this
function as the AMD IOMMU. Its command register has Bus Master Enable set,
and the generic endpoint handoff could not use PCIe Transactions Pending
to establish quiescence. A matched IOMMU control function has a separate
handoff through its capability and MMIO engine state. The failure occurred
before the native xHCI driver could publish the boot disk.

The boot also supplied these observations before root mount failed.

- CPU brand, family `0x1a`, model `0x24`, stepping `0x0`, 24 processors,
  SMBIOS 3.4.0 and two populated memory slots were reported. The kernel
  chose the shared ACPI PM clock. It also reported a calibrated TSC at
  approximately 1.996 GHz.
- The ELAN `0688` touchpad probe reached `0xfedc3000` for the DesignWare
  controller and identified GPIO pin 8 on parent GSI 7. Input delivery to
  the desktop still needs testing.
- The Radeon DMUB reported enabled and mailbox ready. Inbox1 reported
  8192 bytes with equal read and write offsets (`2688`). Outbox1 reported
  size zero. DIG 0 was active in SST DisplayPort mode. Panel sequencer 0
  reported digital power and backlight on, while sequencer 1 reported both
  off. These are read-only snapshots of the retained display state.
- Both audited AMD bridges reported PM capability at `0x50` and identified
  `0x54` as PMCSR with value `0x0000`. The downstream ranges were `c4–c4`
  for `00:08.1` and `c6–c6` for `00:08.3`. S5 remained unavailable and
  the FADT reset path was reported available.

## Second boot after the IOMMU handoff correction

The corrective image at commit `10c02db6` got past the remapper check. The
founder's second photograph shows the following stopping point.

```text
AMD-Vi: IVRS control function 000200 idle, PCI command=0x0004
PCI DMA: unaccounted bus master 00:14.3 id=0x790e1022 class=060100
PCI DMA: native storage activation failed: Unsupported
```

The remaining function is the AMD FCH LPC/ISA bridge, revision `0x51`,
Lenovo subsystem `17aa:512e`. In Fedora, the founder read PCI Command `0x000f`,
PCI offset `0x40` as `0x0000001c`, and offsets `0x78`, `0xa0`, and `0xb8`
as `0xffffffff`. The default PCI access path returned the same sampled values
as mechanism 1. Fedora reported only the cascade channel in `/proc/dma`.
These are Fedora runtime observations. The photo establishes the command
bit that Ponderosa saw at firmware handoff.

AMD documents the same `1022:790e` ID on an earlier FCH with a read-only
Bus Master bit that powers up set. That FCH uses separate LPC DMA controls.
The captured `0xffffffff` reads do not establish the state of those controls
on the Strix board. For an eSPI design, AMD documents a separate upstream
memory-posting control, and its newer eSPI driver consumes a firmware-provided
MMIO resource. The captured firmware has no `AMDI0070` device declaration.
Before assigning a policy, establish this board's actual LPC or eSPI DMA
path and its idle or firmware-ownership conditions. Keep programmed I/O to
legacy devices available throughout. [AMD 790e register reference](https://www.amd.com/content/dam/amd/en/documents/archived-tech-docs/programmer-references/55072_AMD_Family_15h_Models_70h-7Fh_BKDG.pdf#page=880) · [AMD eSPI controller proposal](https://lkml.iu.edu/2608.0/05939.html)

## FCH DMA ownership comparison

Fedora leaves Bus Master Enable set on `00:14.3`, with no native PCI driver
bound to that function. Its AMD-Vi group 13 contains `00:14.0` and `00:14.3`
and reports translated mode `DMA-FQ`. `reserved_regions` contains the MSI
aperture `0xfee00000`–`0xfeefffff` and reserved range
`0xfd00000000`–`0xffffffffff`. It lists no direct-mapped memory. The SMBus
function is bound to `piix4_smbus` and reports Bus Master Enable clear.

Linux installs an initial table that blocks device DMA, enables AMD-Vi and
flushes its caches, then gives drivers their domain mappings. Its early
enable path has no prerequisite to clear the PCI command bit of every
function. Microsoft's Kernel DMA Protection requirements assign preboot
isolation to firmware and call for disabling unneeded PCI root ports' bus
mastering across `ExitBootServices`. Those requirements give a different
handoff baseline from the idle remapper observed on this ThinkPad. [Linux AMD-Vi initialization](https://github.com/torvalds/linux/blob/master/drivers/iommu/amd/init.c) · [Microsoft firmware handoff requirements](https://learn.microsoft.com/en-us/windows-hardware/design/device-experiences/oem-kernel-dma-protection)

The captured IVRS places both FCH functions under one AMD-Vi unit. Neither
function has an IVMD memory range, PCI alias or named ACPI DMA owner. It
also associates `00:14.0` with an I/O APIC and HPET. The I/O APIC entry
requests `SysMgt=1`, which authorizes upstream fabric management messages.
The Ponderosa boot policy leaves RAM DMA denied for both functions and
preserves that fabric message policy and the existing interrupt delivery.
It leaves the FCH command and I/O decode registers alone. The rule is scoped
to the observed FCH and Lenovo subsystem IDs, requires an idle AMD-Vi
remapper covering the pair, and does not permit direct DMA fallback. [AMD IOMMU device table semantics, Tables 7–10](https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/specifications/48882_IOMMU.pdf#page=66)
