# M47d · Desktop and File Manager refinements

## Using the desktop

Open File Manager → Settings (Ctrl+,) to choose List or Icons
and whether to show hidden files. The initial defaults are List and Hide.
OK saves both choices for your account and resets this window to follow
them. Ctrl+1 (List), Ctrl+2 (Icons) and Ctrl+H (Show Hidden Files) change
only this window. Each override lasts until you close the window or
confirm Settings there. Other windows follow settings they haven't
overridden.

Icons use 48×48 artwork with centered labels. Names wrap across up to
three lines. A trailing `...` marks overflow. Drag a file or folder onto
empty space in its own Icons pane to place it. Use arrows,
Home, End and the wheel to reach entries after resizing. Each wheel
report reveals the next obscured tile. Short windows lose the Icons
heading first. In the smallest panes the grid takes over the client
area, with labels alone when a thumbnail would not fit. Ctrl+L still
opens the address field. Enlarge the window to restore the sidebar
and status bar.

Menu → Shut Down… opens with Shut Down selected. Select Shut Down,
Restart, Log Out or Lock with arrows or a click. Enter or OK confirms.
Escape, Cancel and the close button dismiss the dialog.

Under Control Panel → Power, choose the moving clock or Flurry, set an
idle interval in minutes and choose whether to lock. Zero disables the
timer. With locking enabled, wake reveals the normal password prompt.
An incorrect password leaves work behind the lock screen.

## Ownership and failure paths

* File Manager saves icon_view and show_hidden_files in ~/etc/file-manager.jsonc.
  The icon worker resolves launcher registrations and application
  shortcuts and reads embedded PNGs using the shared ELF section reader.
  It never launches a program to obtain its icon. Missing artwork on
  recognized executables falls back to the program image. List and
  Properties still use 32-pixel previews.
  Each window owns placements by directory and literal name until close.
  Local placement uses the drag serial and pressed tile without issuing
  a filesystem operation. Existing file and folder drag eligibility
  applies. A placement allocation failure returns to List with an error.
* The shell owns pending selection under Menu capture. Confirmation uses
  the existing session action route and failure notice. Secure attention,
  power authorization and orderly shutdown stay on their existing paths.
* Personal power overrides in ~/etc/power.jsonc are screen_saver_minutes,
  lock_on_screen_saver and screen_saver_flurry. The scene lock serializes
  input and idle expiry. Unlocked activation resets client input,
  cancels grabs and stops repeat. The input worker clears held keys
  and buttons across all sources before consuming the wake report.
  Lock toggles survive. Press a held modifier again to use it after wake.
  For locking the compositor hands the seat to init at
  expiry. The unlock greeter draws the saver and consumes wake before
  authentication. Both use payloads/saver.rs. The clock uses local time
  with UTC fallback. Particle work is bounded. No new syscall.
* On a fresh live image, the first authorized command previously funded
  /log/runas/launches in synchronous batches. The builder now allocates
  8 MiB in advance with mode 0600 and the system ACL. It checks block
  count and zero readback and runs e2fsck. An allocation failure fails
  the build. Existing media and installation archives are unchanged.
  Trusted input, authorization and audit writes retain their runtime checks.

## Guest evidence

From the worktree, use fresh output directories. Build the regular image
with just build-system and save it before building the firmware variant
with python3 tools/gultall.py build --system --firmware-desktop.
Each build writes build/gultall-system.img.

```sh
for trial in 0 1 2 3 4 5 6 7
do
    python3 tools/qualify_m47d.py build/m47d-app-menu.img build/check-$trial "$trial" || exit 1
done
python3 tools/qualify_desktop034.py build/m47d-app-menu-usb.img build/check-usb
```

KVM screenshots and serial logs are under build/<trial>/guest locally.

The current results are at the top of MILESTONE_HANDOFF.md. The following
observations describe the earlier builds before the settings dialog.

* final-action0 through final-action3 exercised all three cancellation
  paths with Editor open, then lock, logout, power off and reset separately.
* files6 exercised two windows, hidden names, selection, repositioning,
  resize, context menus and opening folders in both views. Disk checks
  preserved visible and hidden contents. Menu and navigation screenshots
  supplement assertions. The splash showed Milestone 47d and the version
  checks included fetch and /sys/summary (0.47.4).
* profiles2 used an installed-mode fixture with five sign-ins across
  user and bob. Hidden visibility changed in each account. Separate one-
  and two-minute power settings and lock choices survived sign-ins.
* clock3 and flurry3 observed activation 60.47 s after keyboard input
  and 120.21 s after pointer movement. Checked the draft before expiry,
  different animation frames, pointer dismissal, keyboard wake to the
  lock screen, rejected password and restoration of the same unsaved text.

## DESKTOP-042 measurements

Live USB QEMU/KVM, firmware scanout at 800×600. Each boot alternates
success and Escape twice with fresh prompts. Host monotonic seconds.
Prompt runs from Enter to init readiness. The other columns start at
password submission or Escape, excluding human input time. Repaint
checks the same Terminal title. Pointer checks cursor movement. Done
includes polling, guest pause and disk snapshot time for a shell status
witness, so it bounds command completion from above.

| Boot | Outcome | Prompt | Repaint | Pointer | Done |
|---|---|---:|---:|---:|---:|
| active-before | success | .225 | .197 | .268 | 5.050 |
| | cancel | .194 | .060 | .101 | .650 |
| | success | .184 | .194 | .231 | .780 |
| | cancel | .157 | .024 | .060 | .608 |
| repeat-before | success | .255 | .199 | .271 | 5.058 |
| | cancel | .173 | .025 | .066 | .615 |
| | success | .185 | .193 | .231 | .785 |
| | cancel | .183 | .060 | .097 | .651 |
| active-after2 | success | .296 | .226 | .299 | .857 |
| | cancel | .229 | .062 | .101 | .654 |
| | success | .133 | .195 | .235 | .795 |
| | cancel | .183 | .023 | .060 | .625 |
| repeat-after | success | .278 | .267 | .338 | .887 |
| | cancel | .176 | .061 | .066 | .624 |
| | success | .259 | .201 | .239 | .803 |
| | cancel | .193 | .063 | .101 | .649 |

The longest gap between pointer feedback and the completion witness
was 4.787 s before and 0.564 s after. These are observation gaps.
The guest tests sampled prompt feedback and Resource Monitor activity
and did not measure a continuous visual freeze. The baseline already
returned pointer control promptly. The improvement is specific to cold
command completion. An earlier monitor observer sampled a static area
and timed out. The repeat runs sampled changing CPU and memory readings.

The success path checked /etc/version.jsonc output and zero status.
Cancellation took the failure branch with empty output. The original
shell foregrounded its sleep job and reported 130 after Ctrl+C. Editor
retained the draft and init reported one desktop start.

### Physical qualification update

The founder reported that Run As works on the ThinkPad and directed
that VM qualification suffices for the remaining M47d changes. No
physical timing series was supplied. The procedure below is retained
as a reference for the original comparison.

On the ThinkPad, compare fresh live USB boots of the accepted M47c
firmware build and M47d under the same conditions. Open Resource Monitor,
an unsaved Editor draft and Terminal. Start sleep 180 in the background.
Run `runas Administrator /bin/cat /etc/version.jsonc` and check the
output and status. Clear cached authorization with `runas --forget`
before each fresh trial. Repeat success and Escape twice per boot and
repeat from fresh media for cold timings. Record prompt appearance,
mask feedback, repaint, pointer and keyboard recovery, command return
and longest visible pause by phase without recording credentials.
Exclude password entry time. Check cancellation returns failure without
command output. Verify the draft, monitor and job after both outcomes.
