# R9: requested 1920x1080x32 mode

The founder requested 1920x1080x32 after the R8 ThinkPad photo established that
it is listed while 1920x1200 is absent. Packaging commit `8e96c771b74537a6f87a72852f5082c7899009b1`
changes the shared normal/diagnostic Limine generator, preserves the explicit
3840x2160 high-resolution qualification override and updates README. R9 was
prepared from that clean commit. All three kernel hashes match R8; this is a
boot-configuration change, with no new kernel, syscall, wrapper or version code.

Executed and inspected: all 42 host tests passed; full shell/echo/failure image
builds passed; exact R9 image QEMU demonstrations passed on four CPUs without
HPET. The shell boot log confirms width=1920 height=1080 stride=7680 at 32bpp,
shadow bytes=8294400, Milestone 14 and complete inventories with 30 modes per
QEMU display. Existing shell/environment/filesystem/PATH, clock, respawn, echo
and startup-failure checks passed. The saved Limine config was read from the
prepared FAT volume. No unrelated Rust suite or high-resolution scroll rerun
was required for these packaging-only edits. No physical disk was flashed.

The R9 physical mode selection and performance remain unverified; listing a
mode in firmware is not proof that SetMode succeeds. BOOT 5 latency remains an
open observation, not a claim of a renderer fix. Prior physical shell/Caps Lock
and mode-catalog evidence remains separate. M14 is not accepted or published.
