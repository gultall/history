# POWER-005 — Hide unavailable brightness controls in Power Settings

**Open. Suggested milestone [M54e](../../milestones/54/54e.md).** The
AMD backlight milestone can qualify both available and unavailable panel
controls.

Control Panel's Power applet still shows the brightness heading and
disabled sign-in brightness choices when no backlight control is available.
Hide the brightness section based on the reported backlight capability.
A tabbed layout is an option. If used, hide the Brightness tab when the
controls are unavailable.
[Founder notes](../evidence/m45e/amd-ac-retest/notes.txt) · [Power Settings layout](../../payloads/power_settings.rs#L239)

## Closure criteria

- On a system without brightness control, verify that the brightness
  section is absent and that its controls are skipped by keyboard
  navigation and pointer input. Verify the other Power settings still work.
- On a system with a supported panel, verify that the slider and sign-in
  brightness options are visible, usable, and persist as designed.
