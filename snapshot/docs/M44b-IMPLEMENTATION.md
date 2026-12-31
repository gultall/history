# Power preferences

Open **Menu → Settings → Control Panel → Power**. Edits save under the
signed-in account's `$HOME/etc/power.jsonc`. The desktop shell reads the
battery percentage preference during its existing power poll. Hiding the
percentage frees the space for tray items while the battery gauge, AC plug
and low-charge warning keep using the same telemetry.

The compositor reads the owner's lid and brightness settings. It applies a
fixed or remembered level at desktop startup and records changed selections
in the same JSONC file. The applet owns the settings for percentage, lid
locking and fixed sign-in brightness. The compositor owns the last-level
field. Both use the settings library's conditional atomic replacement, so
concurrent writes to different fields compose. If an account has no stored
level, it starts with the panel's current selection. Physical hardware
without the firmware backlight backend has no brightness slider.

## Display and session authority

The graphics handle stays with the compositor. The preview request is
accepted on the active foreground window's connection in an unlocked
signed-in session. The applet reads the selected brightness from
`/sys/power` and obtains no graphics or panel handle. Both the preview
and firmware keys update the M44 PWM state under the panel lock. The
graphics ioctl additionally requires the active firmware lease, which
stays pinned during the bounded register access.

The kernel tracks physical closures and keeps a pending lid-lock latch
with the armed display lease. A quick reopen keeps the old desktop dark
until lease retirement clears its scanout. The compositor observes the
latch and requests the regular session-lock handoff to init. Init retains
its existing responsibility for the unlock greeter and credential checks.
When the desktop is already locked, the greeter uses the normal M44
blank-and-restore behavior. The compositor also observes the boot-local lid
sequence during an authorization greeter and uses the existing lock
preemption path. A close with automatic lock disabled changes only the
panel state.

If the authorization prompt finishes during a lock request, the compositor
finishes the normal lock handoff before resuming the desktop. The init
worker distinguishes a prompt preemption from an ordinary session lock
request and reports whether the owner already unlocked during preemption.

[Graphics ioctl ABI](SYSCALLS.md#graphics-device-ioctls-m16) ·
[Read-only power report](M44-IMPLEMENTATION.md#userspace)

## Qualification

`just test-m44-panel` exercises brightness and lid sequencing without a
physical display. `just qualify-m44b SYSTEM ENROLLED OUTPUT` uses an
installed GPT fixture with the two standard accounts. It checks the splash
and release, Power's Control Panel and launcher paths, manual lock and
unlock, per-user isolation, and persistence across logout and reboot.
Control Panel owns the applet's category placement under the M43d menu
rules. The designated ThinkPad is required for the full milestone
demonstration.
