# M2: Initial graphical boot splash

M2 adds an original code-drawn Gultall penguin, gray welcome screen, static milestone
indicator and decorative progress bar inspired by classic Mac OS boot screens.
The bar is artwork, not a measured completion estimate. No external artwork,
bitmap dependency, allocator, compositor, new syscall or graphics driver is used.

## Ownership and boot sequence

`core/src/splash.rs` renders scanlines through the existing `Surface` and validated
`Layout`. Integer scaling and centering derive from discovered geometry; modes
smaller than 320x240 retain the textual console. Packed 16/24/32-bit layouts and
channel masks follow M1, and scanline padding is untouched. The artwork's 320x240
coordinate system is a design size, not a device or resource limit.

`kernel/src/framebuffer.rs` retains M1's reserved borrowed aperture and permanent
supervisor UC mapping. Before RAM setup, the BSP publishes the diagnostic text
sink, then renders the splash through the loader mapping, taking the device lock
for one scanline at a time. No AP or task is running. Normal boot records continue
on serial while the splash suppresses ordinary framebuffer text. Panic reporting
uses the existing nonwaiting try-lock and immediately enables text, clearing the
rows it uses. A panic inside a locked scanline can still skip framebuffer output;
lock-independent serial emergency output remains available, as in M1.

A roughly one-second presentation pause uses PIT channel 2 before timer interrupts
or scheduling exist. It restores the speaker/gate state and has a bounded polling
budget per interval. Timeout logs a diagnostic and skips the remaining cosmetic
pause. This deliberately temporary boot-only busy wait is never a runtime wait or
idle policy; it reuses the platform reference already required for LAPIC calibration.

After adopting permanent mappings, before the RAM report and AP startup, the BSP
clears the splash one scanline per lock acquisition. The untouched text cursor
starts at the top, followed by framebuffer geometry, RAM, CPU inventory and A/B/C.
The pause and painting allocate no memory and cannot fail from resource exhaustion.
The existing fallible page-table setup and fatal boot failure policy are unchanged.
No new device locks nest, and runtime console locking remains cell-bounded.

Absent/rejected framebuffers preserve serial-only operation. Small modes preserve
text output. Fatal boot failures during splash display show text when the diagnostic
lock can be acquired. These fallback boots do not satisfy splash qualification.

## Demonstration and physical validation

```
just build
python3 tools/demo_m1.py --capture-splash --cpus 4 --ram 128 --output build/m2
```

The shared capture tool observes the real `SPLASH ready` serial record, pauses QEMU
through QMP, captures `splash.ppm`, resumes, and captures `framebuffer.ppm` after
CPU/A/B/C progress. Inspect both images: assertions on serial alone do not prove
visible artwork or console output. The host never constructs guest pixels.
Manifests include commands, hashes and source state. Existing M1 captures work
without `--capture-splash`; early-panic capture can combine both options.

For another actual geometry, use M1's documented Limine resolution configuration
and virtio-vga procedure. `just build` restores the standard image afterwards.
For the designated ThinkPad, use the existing confirmed `just flash /dev/sdX`
workflow, then observe the Gultall splash and its transition to CPU/RAM and continuing
A/B/C output. Record the tested image/kernel hashes and physical observations.
Do not infer this result from M1's founder-confirmed boot or from QEMU. M2 physical
validation is not yet performed in this workspace.

BOOT-001 remains open, due before M5. VM-001 remains open, due at M3. Neither
blocking condition is reached and no debt closure is claimed. Static art, a short
boot-only polling pause and the inherited UC rendering performance are explicit
limitations; no progress service or future graphics API is implied.
