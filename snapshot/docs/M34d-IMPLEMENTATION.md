# M34d session locking

M36a moves the Security dialog UI to the desktop shell. Init and the compositor
still own the secure display and seat handoff. [M36a desktop shell](M36a-IMPLEMENTATION.md)

On a signed-in graphical desktop, **Ctrl+Alt+Del** opens **Gultall Security**.
Choose **Lock computer**, **Log out**, **Shut down**, **Restart**, or **Cancel** with
the pointer or keyboard. Tab and the arrow keys move the selection. Enter
activates it and Esc cancels. Starting with M40b, **Menu → Lock** also opens
the lock screen. The lock screen accepts the current session owner's password.

The compositor recognizes the chord on the managed seat before sending
Delete to the focused window. The modal captures pointer and keyboard
actions and resets any held client input. Ctrl+Alt+Escape retains the
existing compositor recovery behavior in the signed-in desktop. The
isolated lock screen has no desktop shortcuts. Logout and power actions
use the existing M32a kernel checks for the running desktop's identity and
session. Those actions are available in Gultall Security before locking.

Gultall Security replaces the whole scanout with the wallpaper and a two-column
action panel. The taskbar and windows stay concealed from opening the dialog
through the handoff into Lock. Cancelling redraws the retained desktop.
Regenerate the text-free artwork with `python3 tools/prepare_sas_art.py`
using Pillow and `rsvg-convert`. The compositor draws the labels, account
name and keyboard focus from live state.
[Gultall Security mockup](../gui_mockups/sas.svg)

## Trigger evaluation

The compositor already receives Ctrl, Alt and Delete from the graphical
seat and can consume the chord ahead of the switcher, Menu and clients.
M34d adopts Ctrl+Alt+Del. The designated ThinkPad's Linux inventory
reports the power button as ACPI device `PNP0C0C:00`, distinct from its
keyboard. Gultall uses ACPI for the existing shutdown and reset operations
but does not deliver that device's short presses to its input seat.
M34d leaves the short press unbound. Physical short-press delivery under
Gultall remains unverified and blocks M44 acceptance under ACPI-002.
[M44 power-button debt](../qualification/debt/ACPI-002.md) ·
[ThinkPad input inventory](../qualification/evidence/thinkpad-hardware/input-devices.txt)
[Power and firmware implementation](M26-IMPLEMENTATION.md#platform)

## Input, display and authentication ownership

The compositor keeps the scene, client connections and renderer workspace.
On Lock, its input worker stops at the current report boundary and parks.
Its renderer presents a full black frame, releases the existing graphics
lease, and sends one private request to init. Init suspends the compositor's
input domain on the seat, which discards its pending records and denies reads
and snapshots. The unprivileged clients retain
their existing access to submit window updates but receive no keyboard or
pointer events from the locked interval.

Init provisions two one-slot endpoints and one dormant worker per signed-in
desktop generation. The renderer can have one handoff outstanding.
Neither endpoint is published or delegated to
client applications. For every lock, init opens a separate display
description, creates a fresh greeter seat subscription, and starts the
existing trusted userspace greeter in password-only mode with fresh
sensitive credential channels. Sign-in and unlock are separate process
instances of the shipped executable. The unlock greeter has its own confined
kernel principal, associated with the active owner's session for retirement.
It has no account home, console stream, desktop IPC directory or power
eligibility. Kernel admission denies process creation and VFS writes and
mutation. Init starts this greeter only after suspending desktop seat
delivery. The helper waits for init to release its temporary grant source
before it accepts input. Physical state continues to update for the helper's reader.
Text console input remains deselected throughout.

The per-greeter verifier uses M32a's protected account store, Argon2id,
single in-flight request, buffer scrubbing, and minimum failure delay.
For unlock it resolves the owner by the immutable account UUID retained
at session admission. It consults the protected store at each attempt so
later password changes apply. Unlock does not create a session, rerun
login actions, or trust a username or account ID from the screen.

Init closes the helper's kernel session and private credential channels,
then waits for device-handle and verifier retirement before resuming the
compositor's seat domain and acknowledging the handoff. The renderer
funds and paints a new frame before waking the input worker. Its new
snapshot discards queued input through that boundary. Held keys and buttons
are ignored until a fresh press. Scene and input state use the
existing scene mutex. The renderer and input worker wait outside that mutex.
The lock worker owns the active greeter. Session retirement closes its
request endpoint, cancels any active handoff, and joins the worker before
releasing its borrowed resources. Init retries a failed helper while the
desktop remains concealed. Three consecutive launch or service failures
invoke the existing authenticated session teardown and return to sign-in.
A failed password or unavailable verifier leaves the screen locked.

The existing seat and login descriptors support two new operations
documented in the syscall reference and C and Rust libraries. Graphics,
IPC and spawn descriptor layouts retain their existing interfaces. The
private unlock protocol adds a one-byte startup signal on the reply channel.

## Qualification

Run `just qualify-m34d SYSTEM ENROLLED OUTPUT --accel kvm` with the built
production image, a disposable enrolled M33 fixture containing the two
Bitblast accounts, and a new output directory. The driver verifies the
configured splash label, desktop action dialog, cancellation, lock, rejection,
owner unlock, retained application state, live background work, logout and
both power transitions. It uses QEMU input and scanout and verifies Editor
and job output from native filesystem bytes. It holds Shift and a mouse
button across the second unlock and checks that the next typed letter is
lowercase and the retained Editor remains active.

For kernel seat routing coverage, run `python3 tools/qualify_m12d.py --mode
lock-routing --cpus 4 --ram 512`. It asserts that the suspended queue rejects consumption
and stays empty while the helper queue receives reports. It also checks the
fresh resume boundary and retained hardware state.

To check the unlock principal from the actual helper, build a separate
production-layout image with `GULTALL_M34D_CONFINEMENT_TEST=1` and give the
M34d driver `--confinement`. Both lock screens reach readiness only after
the helper verifies its principal, denied spawn, denied write and create in
a writable fixture, denied session directory access, and EACCES for the
shutdown request through call 54 operation 1. The driver requires a separate
call 54 probe result for each of the two unlock helpers.
