# DEVICE-006 — Support native SATA disks through AHCI

**Open. Filed during M45h.**

UEFI can load Gultall from a SATA disk, but the kernel has no AHCI
driver to take ownership of the controller and mount that disk after
firmware boot services exit. The existing native storage path prepares
USB xHCI and NVMe controllers. VirtIO block is a separate virtual
transport.
[PCI storage activation](../../kernel/src/pci.rs) · [Boot volume selection](../../kernel/src/boot.rs)

## Closure criteria

- Discover PCI AHCI controllers by their interface and validate their
  BARs, ports, firmware handoff and DMA resources before activation.
  Publish disks to the existing block-device and GPT identity paths.
- Qualify reads, writes, flushes and orderly shutdown on QEMU and at
  least one physical SATA controller. Install to a disposable SATA
  drive and verify boot and persistence after removing the installation
  medium.
- Exercise absent devices, command timeouts and partial initialization.
  Keep DMA backing pinned until quiescence is established and preserve
  access to independent storage. Keep RAID and legacy IDE modes outside
  the AHCI qualification unless they are separately implemented.
