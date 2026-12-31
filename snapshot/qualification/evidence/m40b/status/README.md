# M40b clock and Menu controls checkpoint

The integrated candidate has a separate [M40b qualification record](../tray/README.md).

Source commit `1854e716c0967d2cf9e6c0fdc8e443b22ce4df32` on
`milestone_40b_dev`, based on annotated `milestone_40a` at
`03d8f39b0beaed02a5ed155988061464d4f910d5`.

`just fmt`, `just lint`, `just test-window-policy` (108 tests), and
`just build-system` passed. The clock tests cover both Denver DST boundaries,
unavailable UTC and the unsupported conversion range. The panel layout test
checks that a crowded task list leaves space for the clock. Call 43's
argument, result and error behavior match the existing syscall reference and
C and Rust wrappers. The clock consumes that interface directly.

The installed-system check ran with KVM, four vCPUs, 1 GiB and an 800 × 600
display. It captured the clock and startup label **Milestone 40b**, verified
release **0.40.2** in `fetch` and `/sys/summary`, and kept unsaved Editor text
through pointer and keyboard activations of **Menu → Lock**. Ctrl+Alt+Del
still opened Ponderosa Security, and Escape restored the same Editor.
**Menu → Log out** returned to sign-in. The second account opened a fresh
Terminal and wrote its own input witness after the previous windows retired.
**Restart** and **Shutdown** reached the QEMU reset and power-off events in
separate runs. Physical ThinkPad transitions were not exercised.
[Clock](clock.png) · [Lock screen](locked.png) · [Restored Editor](unlocked.png)
· [Fetch](fetch.txt) · [System summary](sys-summary.json) · [Guest serial logs](guest-serial.tar.gz)

The clock occupies the right side of the taskbar with the divider shown in
the desktop reference. It displays 24-hour time with MST or MDT. It samples
UTC once per second and requests a new frame only when the label changes.
The first guest attempt sampled a blank part of the Editor buffer and stopped
before Lock. The repeat used the first text row and completed all three runs.
[Desktop reference](../../../../gui_mockups/01-desktop-and-windows.png)

```sh
just qualify-m40b-status build/ponderosa-system.img \
    build/m40a-vm004-boot-candidate/boot.img build/m40b-status-guest-r2 --accel kvm
```

Five interleaved KVM boots per image reached graphical sign-in on the first
attempt. The M40a median was **9,561.11 ms** and the M40b checkpoint median
was **9,499.80 ms**, a decrease of **61.31 ms (0.64%)**. Both disks used
byte-identical enrolled data. The accepted reference reused the independently
qualified image built from `6d4a18bd`. The commits through the acceptance tag
change review records and evidence only.
[Timing summary](boot-summary.json) · [Per-boot timings and logs](boot-runs.tar.gz)

Tray registration, update, activation and retirement still require the public
tray contract decision in the GUI design. The proposed userspace path uses the
existing session-scoped desktop IPC and delivers activation only to the
registration's owner connection. Existing IPC can delegate receive rights, so
the contract needs to specify how owner exit retires a registration even if
another process retains a receive right. This checkpoint covers the clock and
Menu actions. The full milestone awaits implementation and independent review.
[Tray requirements](../../../../gui_mockups/GUI-DESIGN.md#desktop-icons-and-extensible-tray)
