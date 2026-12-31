# M35 startup progression through graphical login and desktop

The full-screen design comes from the founder's [Gultall Boot Splash.png](../gui_mockups/Gultall%20Boot%20Splash.png), supplied at `/ARCHIVE/checkout/gui_mockups/Gultall Boot Splash.png`. The build extracts the panel, landscape, wordmark and progress-bar artwork from that image. It generates coverage masks from the existing Liberation Sans font. The boot renderer preserves panel proportions and adapts the margins to fill the firmware mode. Modes smaller than 320×240 use text. The renderer supports validated packed 16-, 24- and 32-bit layouts, including row padding.

“Build M35” derives from the authoritative [config/version.jsonc](../config/version.jsonc), also packaged as `/etc/version.jsonc` by the M12c build path. The build date is UTC and honors `SOURCE_DATE_EPOCH`. Invalid or missing version data draws “Version unknown” and emits the existing boot diagnostic. The hardware line comes from the validated processor inventory and the initial usable memory map once the kernel has processed both.

## Startup phases and graphical handoff

Kernel transitions update progress at entry, validated memory, adopted page tables, device/clock setup, processor startup, system-volume mounting and launch of bootstrap init. Init and direct services use [call 41](SYSCALLS.md#call-41-startup_report-m12c). Init announces services ready after observing all configured startup work and advances into session reporting. Init reports greeter launch, acknowledges the greeter's existing ready message after its first frame, and reports desktop launch and compositor readiness. These events leave service dependencies, authentication and readiness authority with their existing owners. Text and maintenance boots complete through the same call. Progress is a coarse phase indicator. Normal boots place the inherited one-second presentation interval after input
activation. The deadline starts when the Escape hint is visible. Installed
init and its services run during the interval. The first graphics acquire
waits for the remaining time before it changes either scanout. Live and
recovery boots keep their pre-init wait. Early diagnostic fixtures keep
the pre-scheduler pause. Timer exhaustion skips the wait.

The firmware graphics worker retires the splash when the first graphical client acquires the aperture. The login UI owns the display on a manual sign-in, with the desktop compositor taking over after authentication. Virtio graphics has a separate scanout. After its first successful present, a separate worker replays the boot transcript onto the firmware output. Console writers append to the bounded transcript until the worker catches up, then resume live output. Escape and text recovery can still reveal the saved text if the worker cannot be started. Once the graphical owner takes over, subsequent stages stay available through serial and the kernel log. A firmware compositor failure retains startup diagnostics through the transition to text recovery.

## Escape and diagnostic ownership

The first artwork omits “Press Esc for more details”. Bootstrap adds that part
of the mockup after an Esc-capable virtio keyboard or the i8042 keyboard has a
live input route and a published worker. A boot with neither keyboard keeps the
artwork without the invitation. Pressing Esc when prompted switches to the
full-screen text console. It replays the captured boot transcript from kernel
entry, then scrolls with live output until the first graphical owner needs the
display. The shortcut uses the existing validated native keyboard path,
independent of userspace console and greeter policy. If an input worker changes
display ownership while the invitation is being painted, the next bounded span
observes the change and stops painting.

The framebuffer lock serializes each splash span or console cell and fences write-combined stores on release. Splash pixels go directly to the validated aperture. The optional RAM shadow starts blank while artwork owns the display and holds only text. Shadow allocation failure retains the direct framebuffer path. The early transcript has a 128 KiB byte budget with a one-bit stream tag stored per entry. It starts before the timestamped kernel log and covers the mirrored kernel and userspace console streams. A pathological amount of output evicts the oldest entries and displays an omission notice. Serial remains live throughout. Fatal output can reveal the retained text through the existing best-effort, try-lock emergency path.

With a final partial scanout page, each visible byte must belong to a Limine framebuffer reservation, and the page envelope must be clear of any other memory kind. Both the loader handoff and permanent WC mapping retain the validated aperture, with no allocator or write-back alias. Rendering never touches unused bytes around the aperture or scanline padding.

## Reproduction

```sh
just build-system
just qualify-m35 build/gultall-system.img ENROLLED_BITBLAST_IMAGE build/m35-guest --accel kvm
```

The driver assembles disposable installed disks using the two fixture accounts.
The virtio graphics run checks the sign-in screen and the firmware transcript
on their respective outputs.
The graphical runs at 800×600 and 1920×1080 add one native required `sleep`
service so the real service phase can be captured. Two Escape boots use the
shipping service set and test PS/2 and virtio separately. The driver verifies
that the entry artwork omits the invitation and sends one Esc press when the
invitation is first visible. A fifth boot removes the greeter from a disposable
disk and verifies that init retries and opens the text maintenance shell with
the failure visible. Checks cover the artwork, packaged
version, build date, inventory, progress, transcript, sign-in and desktop.

On the designated ThinkPad, boot the installed image normally and observe the Gultall screen, hardware inventory, M35 build label, graphical sign-in and desktop. Reboot and press Esc once when the invitation first appears. Observe the full-screen transcript, sign in and verify that the desktop takes over. Record the image fingerprint, the firmware mode, keyboard, and any serial or on-screen failure output. Use a disposable installation or an authorized target prepared under the existing installation procedure.
