# POWER-006 — Support additional internal panel brightness controls

**Open. Filed during M45h.** The AMD panel work is tracked by
[M54e](../../milestones/54/54e.md). This record covers the broader
backend discovery and qualification beyond the existing Intel path.

The native panel backend requires a particular Intel DG2 device and Lenovo
subsystem. Firmware framebuffer output can work on machines where
Gultall has no authority to change the active panel's brightness.
[Native panel backend](../../kernel/src/panel_backlight.rs) · [Unavailable UI controls](POWER-005.md)

## Closure criteria

- Discover the active internal panel and choose a supported native or
  firmware backlight backend from its reported capabilities. Establish
  register and display ownership before writes and avoid changing an
  unrelated output.
- On additional physical hardware, verify that keyboard and settings
  changes adjust the actual panel, report the applied level, and preserve
  the expected setting across sign-out and reboot.
- Retest the existing Intel panel and a display without an exposed
  backlight. Keep brightness unavailable when the operating system
  has no supported backend.
