# ThinkPad Linux hardware evidence

Collected by the founder on the designated ThinkPad P16 Gen 2. Clock capture: 2026-11-15 19:26:40 MST / 2026-11-16 02:26:40 UTC. Inspected during the 2026-11-15 planning session. These are Linux observations, not Ponderosa acceptance evidence.

Source archive: `ponderosa-m15-hardware.35ZB5E.tar.gz`, supplied at `/ARCHIVE/media/VOLUME-A/`.
SHA-256: `40b28e5994990d4e8084b4d6c8722665ab757bf8e4b349f67be137f3916354d0`.

Selected text captures are retained verbatim beside this index. `kernel-log-excerpts.txt` contains selected original lines, prefixed with their line numbers in the archive's `kernel-log.txt`. The source archive also contains PCI detail, input ancestry, resource inventories and binary ACPI tables (including DSDT, SSDTs, ECDT, FACP, APIC, HPET, DMAR and NHLT). Those full captures are not copied into the repository; in particular raw firmware tables can contain machine-specific licensing/identity data. Keep the original archive available for later focused analysis. The earlier `thinkpad-acpi.dat`, `dmesg.acpi.txt` and `iomem.txt` on the drive are not the basis of these findings.

The ACPI-table collection reported no errors. `/dev/input/by-id` was absent; device identities are available through the captured input inventory and ancestry. No target-changing commands or Ponderosa physical tests were performed during this review.

[Milestone-specific findings and open questions](../../../docs/THINKPAD-HARDWARE.md) interpret this evidence. PCI model labels are the Linux capture's labels; controller IDs do not establish disk capacity, media ownership or a safe installation target.

A later founder-authorized capture retains the ACPI tables used for M44
battery and brightness diagnosis. [P16 ACPI evidence](p16_acpi/README.md)
