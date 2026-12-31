# M47a native UI implementation and migration audit

## Interaction defaults

The application name labels the first menu. Alt+A opens it. About appears
by default, followed by application commands including Settings where
available, then Exit. The shared menu bar owns navigation, type-independent
command dispatch, shortcut display, marks, submenu positioning and scrolling.
A check represents an independent switch. A radio mark represents the
selection within a group. The icon gutter also accommodates those marks.

Use the established Gultall chord when one exists. Otherwise follow the
Windows 2000 convention for that action. Common document commands use
Ctrl+N, Ctrl+O and Ctrl+S. Selection, Cut, Copy, Paste and Undo use Ctrl+A,
Ctrl+X, Ctrl+C, Ctrl+V and Ctrl+Z. Alt+F4 requests normal close, including
any application confirmation. Terminal reserves the ordinary Ctrl chords
for the console and uses its established shortcuts. A double-click on free
space in Terminal's tab strip opens a shell. Fixed settings and monitoring
pages cannot create more pages.

The desktop uses blue and charcoal gradients, rounded action buttons,
a common title treatment, high-contrast pointer and shared menu artwork.
Use the app's launcher icon and available version in About. The default
About is modal within the host surface. Owned dialogs have their own
compositor window and keep their caller's selection and draft alive.

## Native applications

The installed header is /usr/include/gultall/ui.h. See the [C declarations](../payloads/lib/ui.h)
for lifetimes, descriptor limits, callback results and field meanings.
The examples in /usr/share/examples include a greeting form, the control
sampler and Lanterns. Build a copy in a writable directory on Gultall.

```sh
cd ~
cp /usr/share/examples/form.c .
clang -g -O0 form.c /lib/libgultall_ui.so.1 -o greeting
./greeting
```

`gultall_ui_v1_run` uses the default menu. `gultall_ui_v1_run_menus`
adds caller-defined menus and an optional About opt-out. Array order defines
focus traversal. Controls can stretch or follow the right or bottom edge.
A process can run one hosted form at a time. It borrows descriptors through
return and passes text to a callback only for the duration of the call.
The toolkit supplies labels, buttons, single-line fields, checkboxes, radio
sets, sliders, lists, combo boxes and tabs. Existing clients can use the
shared Rust controls and scrolling policy without adopting the form runner.

## Application inventory

| Area | Shared behavior and exceptions |
| --- | --- |
| Editor and Paint | Shared menu, picker, error, clipboard menu and control painting. Editor retains its source buffer, highlighting, preview and history. Paint retains its canvas, tools and text draft. A text undo stays separate from canvas history. |
| File Manager, Find and File Associations | Shared field editing, picker, chooser, prompts and error handling. File rows and trees retain native path bytes, metadata, drag targets and selection semantics. |
| JSON Editor, Font Viewer and Image Viewer | Shared menus and owned failures. Tree editing, glyph coverage, font samples and image playback retain their own rendering. |
| Terminal and Resource Monitor | Shared menus and tab artwork. Shell sessions have independent input and output. Process tables, live charts and console grids remain specialized. |
| Keyboard, Mouse, Power, Date and Time, Appearance, Clipboard Preferences and Automatic Login | Settings actions and failures use common drawing and dialogs. Editable test, font, numeric and time zone fields use selection and clipboard editing. Mouse timing and keyboard repeat use the draft settings. |
| User Manager | Shared menus, non-secret account fields and error boxes. Action artwork distinguishes account operations. Password buffers have no Cut, Copy, Paste, undo history or text context menu. |
| Control Panel, System Properties, Welcome and Clipboard Viewer | Shared launch and preference error handling. The icon directory, machine inventory, tip paper and history previews retain their own layouts. |
| Games, Stickers and Calculator | Shared window menus. Game surfaces, sticker artwork and calculator readouts remain application content. Game-rule feedback, arithmetic results and invalid moves are part of that content. Storage and document failures use dialogs. |
| Launcher and shell | Search uses the shared field and context menu. The shell paints the taskbar, calendar, clock, tray and launcher. The login and authorization surfaces retain their private input handling. |

## Lifetime and failure handling

Ordinary fields use the focused window's clipboard transport. An edit,
selection change or reset invalidates outstanding work. Cut waits for
publication before removing text. A non-secret field retains a single
inverse edit. The source editor and Paint share the popup while keeping
their own clipboard transactions. A status probe does not replace a
document transfer.

Launcher search has no managed window endpoint. Its private request carries
the input epoch, accepts only the current UTF-8 text representation and is
limited to 96 bytes. The compositor checks attachment, menu capture, session
state and epoch. The clipboard rejects exchanges while suspended. No history
enumeration is exposed to the launcher. Oversized or multiline paste leaves
the query intact. Closing the menu destroys the field and its undo state.

Publish the parent before opening an owned error box. Drop any mutable
window borrow before dispatching dialog traffic. An alert within a settings
dialog is serviced alongside its parent. Terminal continues servicing the
console. The file picker draws a modal message on its own surface using the
same mechanism as overwrite confirmation. The picker blocks edits behind
the message. Errors wrap according to measured glyph advances. Ordinary
progress, stale data indicators and actionable preference guidance remain
in the window.

## Selection, copy and game behavior

Properties uses the same field for drawing, hit testing and clipboard
requests. Owner changes retain the account-name byte limit. Permanent
Delete snapshots the selected paths before confirmation. The worker tries
the remaining targets after an individual error. The window retains the
failure while refreshing the listing, even if the refresh finishes before
the next frame.

Stickers retains the editable piece and separately snapshots its rendered
pixels for an asynchronous PNG clipboard job. The selected size, orientation
and caption color are preserved. The page background and selection border
are excluded. Text coverage supplies alpha for captions. While entering
a caption, editing commands apply to the 32-character ASCII field. Pasting
a sticker in the same window creates a new editable piece.

Summit Stacks uses the current session double-click interval. A quick move
tries a legal foundation first and then an empty cell for a tableau card.
After a successful move, the game tries only foundation moves on a copy.
Each promotion removes one remaining card and can only advance its suit.
A complete plan replaces the board and uses normal win and score handling.
A blocked plan leaves the player's last move intact.

## Crash reports

The [call 58 descriptor](SYSCALLS.md) retains the previous 328-byte and
336-byte forms. The 376-byte version also reports the load bias and SHA-256
of a faulting interpreter or shared object when available. Fault capture
uses a nonblocking address-space lookup. The bounded worker hashes retained
image snapshots. The report reader checks the exact ELF before using its
debug information. Older records, contention at fault time or stripped
images can leave source information unavailable. The tool reads recorded
faults and does not attach to a running process.

## Reproducing development checks

Use fresh output directories. The Power test requires an enrolled fixture
with the standard user account and default Power settings. These scripts
use disposable disks and leave the interactive preview alone.

```sh
python3 tools/qualify_m47a.py build/gultall-system.img build/m47a/forms --accel kvm
python3 tools/check_m47a_editor.py build/m47a/keys build/m47a/mouse --capture build/gultall-system.img --accel kvm
python3 tools/qualify_m47a_crash.py build/gultall-system.img build/m47a/reports --accel kvm
python3 tools/qualify_m47a_delete.py build/gultall-system.img build/m47a/delete --accel kvm
python3 tools/qualify_m47a_power.py build/gultall-system.img ENROLLED_IMAGE build/m47a/power --accel kvm
```

The Editor check uses two fresh 800 × 600 sessions. It opens the bundled
form.c, inspects Automatic, overrides it with Plain Text, dismisses one
menu level at a time and restores detection while Preview stays checked.
The pointer sequence crosses the submenu boundary and measures the window
after diagonal, right edge, bottom edge and minimum-size drags. To recheck
existing captures, omit `--capture` and pass the two directories containing
the PPMs. The forms check also builds controls.c with `-DOMIT_ABOUT` and
verifies that the first App command exits. The deletion check uses two
disposable disks and checks the remaining files after cancellation,
confirmation and a concurrent rename. The crash script deliberately faults
guest test binaries, repairs Lanterns in Editor and retries after rebuilding.
Physical fault, repair and rebuild evidence is still required from the ThinkPad.

## Corrective verification

- **R47A-01.** Shell editing retains the prompt row after Terminal reflows
  a one-row command. The repaint checks the previous displayed extent as
  well as the replacement. The viewport remains available for input that
  wraps. The installed input check completed before resize, twice after
  widening, and twice after shrinking. Ambiguous completion still listed
  candidates. The same check against the reviewed system partition failed
  at the first completion after widening.
- **R47A-02.** About consumes both Terminal paste chords and invalidates a
  queued request or clipboard fetch when the overlay opens. Modifier and
  release tracking remains active. The installed check verified the
  unfinished command on disk after applying both chords in About, then
  successfully pasted text into the shell after dismissal.
- **R47A-03.** A cascade remembers where the pointer opened its newest
  child. A stationary click there stays with that gesture even when the
  child covers its parent. Host coverage includes two consecutive
  overlapping submenus and a separate pointer choice. The installed
  Controls check retained Summer after the stationary click and changed
  the selection after a separate keyboard choice.
- **R47A-04.** The syscall reference and C and Rust comments distinguish
  main digest loss from optional module attribution. The diagnostic
  kernel runs the digest admission and completion checks with unavailable
  worker, failed module read and failed main read results. Diagnostic
  crashd verifies the actual 328- and 336-byte prefixes of the 376-byte
  record, untouched buffer tails, and rejection of a 335-byte size. The
  library fault reached persistent history on this image after those
  checks. Production retained the main and library DWARF results.
- **R47A-05.** Date and Time Settings clears earlier feedback on Apply and
  reports clock, preference, time-zone search and clipboard failures in
  the shared owned error dialog. The installed observer verified the
  skipped-time error, both offset choices for the subsequent repeated
  time and a blank status area beneath them. The same run verified
  per-user settings, authorization denial, the owner's RTC update and
  reboot persistence.

```sh
python3 tools/check_m47a_input.py SYSTEM SINGLE_USER_ENROLLED OUT/input --accel kvm
python3 tools/qualify_m40b_clock_settings.py SYSTEM TWO_USER_ENROLLED OUT/clock --accel kvm
python3 tools/qualify_m36b.py SYSTEM TWO_USER_ENROLLED OUT/desktop --accel kvm
GULTALL_M39D_PAGING_TESTS=1 python3 tools/gultall.py build --system --system-image OUT/crash-fixture.img
python3 tools/qualify_m47a_crash.py OUT/crash-fixture.img OUT/legacy --accel kvm --case library
```

The corrective runs used host KVM, four vCPUs and disposable 800 × 600
guests. The full M36b run verified the score file, Editor file bytes and
Terminal job and environment markers after the game, Editor and Terminal
sequences. Existing M47a forms, Editor pointer and keyboard, main and module
crash, File Manager deletion, and Power scripts also passed. The
production build packaged the exact version configuration and displayed
Milestone 47a on the splash. Guest `fetch` and `/sys/summary` reported 0.47.1.
No milestone metrics were collected during fixup.

Additional guest captures show a single-character emoji and a multi-code-point
emoji in the source and preview, with both preview lines rewrapped at the
smaller width. Clipboard Viewer decoded the two Stickers copy entries and
showed the transparency checkerboard and the colored artwork for both. The
Editor host test also injected a stale Paste reply and a late Cut completion
after Undo, preserving the restored text and selection.
The `icons-before4` and `icons-after4` captures compare the toolbar, account
list and portrait, Properties, and both populated tag lists at native size.
The corrected account silhouettes and distinct add and retire badges are
visible within their bounds. Tag icons remain aligned with their labels.

Run logs and images are under `build/fixup47a/`. The production image
`gultall-system.img` has SHA-256
`db07f333752353330f5d50bd75ddd2aa307669c890993745efc81bfd8a140fe2`.
The diagnostic image `crash-fixture.img` has SHA-256
`cc73cf91a707c90023d1f932961f269f31959b51f8df251d16a431b5a070f104`.
These runs supplement the independent review captures. The production
image can be used for the pending physical ThinkPad demonstration.
The corrective commits are ready for independent re-review. Remaining
acceptance evidence includes the physical sequence, the live Summit
Stacks endgame and quick-move cases, the File Manager clipboard icon
comparison, forced stale delivery in an installed shared textbox, and
representative guest failures across the other converted error paths.

## Second corrective review

This round continues on `milestone_47a_dev` from the accepted M46i base
`6b0cdfc1`. The reviewer tested `4d19e979` and committed the findings
at `d4f9d6b2`. The corrective code and observers are in `6be1576b` and
`29add22c`.

- **R47A-06.** Terminal Settings reports an unreadable or invalid font
  preference once in a dialog owned by Settings. The paste preference
  remains usable. Terminal shows an owned error for failed window, tab,
  session and paste actions. The tab-limit dialog gives the user a way to
  proceed and leaves the existing shells available. Opening File Manager's
  Permissions tab reports ACL inspection failure in a dialog owned by
  Properties. Clipboard Viewer reports preview read and decode failures
  in the shared error dialog. Its trusted-handoff banner still describes
  temporary clipboard state. The audit retained data availability,
  progress and game-rule feedback in the respective surfaces. The installed
  regression exercised an invalid font path, the ninth tab and a file with
  inaccessible permissions. The diagnostic run also exercised an invalid
  clipboard preview. In the error runs before the final fix, Escape could
  reach the alert or Settings during a frame upload. The close event already
  recorded in the client now takes precedence over the canceled upload.
  Hosted forms use the same rule and preserve their callback result.
- **R47A-07.** Shared fields apply Select All during event dispatch. A second
  context menu computes Cut availability from the new selection even if
  the two commands arrive between clipboard steps. Clipboard operations
  still finish outside input dispatch and are subject to the current field
  epoch. Cut removes text after publication. The Editor host suite contains
  a test that dispatches the two menus without a transfer step. The forms
  run observes the selection, tests Cut and Undo, then repeats the rapid
  operation. In an installed diagnostic guest, a worker held a successful
  paste response before completion. A positive control applied the response
  to the active field. For the second request, the hold marker preceded Tab,
  the completion marker was absent after Tab, and the callback wrote
  `birch\n` after completion. The timing and decode instrumentation was
  confined to the diagnostic build.
- **R47A-08.** The historical observer could proceed on a title-color change
  before a game window and its menu retired. The combined observer now waits
  for the desktop behind each game. It waits for Editor focus and checks both
  saves before teardown, observing the final status change and reading
  `A\tcb` from the installed data partition. The final disk check also
  verifies the Scopa score, foreground-job marker and retained shell
  environment. The combined sequence completed unattended in KVM. The
  prior incomplete combined results remain historical evidence.

The corrections change desktop event ordering and error presentation.
The kernel, crash record and native ABI are unchanged. The two bindings
and syscall reference therefore continue to describe the same contract.
No debt records were closed during fixup. The ThinkPad fault, report,
repair, rebuild and retry remain for physical validation.

The artifacts and transcripts are under `build/fixup47a-round2/`.
`review-SHA256SUMS` identifies the packaged review image
`gultall-review.img`, the guest regression image `handoff.img`, and
`clipboard-diagnostic.img`. The packaged image adds the distinction
between the configured tab limit and a system-wide open-resource error.
`clipboard-diagnostic.patch` and `delayed.py` record the fault injection
and installed guest driver. Earlier standalone run directories contain
superseded failure captures and preliminary passes.

```sh
just fmt test-window-policy test-terminal-grid test-editor test-file-manager test-shell-rust
python3 tools/check_m47a_errors.py SYSTEM SINGLE_USER_ENROLLED OUT/errors --accel kvm
python3 tools/check_m47a_input.py SYSTEM SINGLE_USER_ENROLLED OUT/input --accel kvm
python3 tools/qualify_m47a.py SYSTEM OUT/forms --accel kvm
python3 tools/qualify_m36b.py SYSTEM TWO_USER_ENROLLED OUT/desktop --accel kvm
python3 tools/qualify_m47a_crash.py SYSTEM OUT/crash --accel kvm
```

Formatting, host regression tests, the affected Clippy checks and the
production build passed. The broader lint sweep was interrupted during
a later kernel configuration. The installed and live guest checks used
host KVM and disposable disks. The version file extracted from the
packaged system partition matched `config/version.jsonc`.

The packaged image passed the installed error and input regressions.
On `handoff.img`, the forms run verified the M47a splash and release
`0.47.1` in `fetch` and `/sys/summary`. The combined desktop run
verified the live and final disk witnesses. The crash run resolved the
main fault to thread 61 in `play` at `lanterns.c:28`, verified the
Editor repair and successful retry, and resolved the separate library
fault to thread 63 in `toggle_light` at `light.c:1`.

The corrected milestone is ready for independent re-review.

## Third corrective review

The accepted M46i base is `6b0cdfc1`. The independent reviewer tested
`f93057fb` and recorded R47A-09 in `29adc624`. Terminal's correction and
paste regression are in `f3e7c56e` on `milestone_47a_dev`.

Terminal previously cleared a queued paste or retired its clipboard job as
stale when a subsequent shell key arrived. Both paths lost the feedback.
Terminal now tracks queued and fetching requests in the window's input
state. A shell key retires either state, forwards the key immediately and
sets **Terminal: paste canceled** in the title. A new request or a session
change clears the notice. Focus resets and modal entry retire the pending
target silently. The window retains the canceled worker until it completes
and discards the result. The existing console transfer admits validated
bytes before any subsequent key is delivered through its FIFO. The kernel
ABI, native wrappers and syscall reference still describe the same contract.

The production KVM run recorded exact `oakelmx` bytes after an admitted
paste. A separate diagnostic build held successful `elm` replies before
publishing completion. The interrupted guest wrote exact `oakx` bytes
while the worker was still held, and the active title visibly reported the
cancellation. A subsequent command succeeded after the obsolete reply.
Focus loss and refocus during another held reply produced exact `oakx`
bytes without displaying the keyboard-interruption notice. Host policy
tests also cover interruption before worker start, modifier and key
releases, input reset, and About isolation.

The crash observer now waits for Editor's line display to advance before
sending each subsequent navigation key, then verifies the entire saved
file byte for byte. In KVM the final pre-edit capture showed line 28 and
the deliberate trap. The report matched thread 61 in
`play` at `lanterns.c:28` and thread 63 in `toggle_light` at `light.c:1`.
The Lanterns repair, rebuild and retry passed.

Formatting, 343 selected host tests, Terminal Clippy and the production
build passed. The KVM forms run checked the splash and release `0.47.1`
in `fetch` and `/sys/summary`. The packaged version file matched the
configuration byte for byte. Installed input and owned-error checks
passed. A separate installed run exercised a missing font on Apply and
a missing Mouse executable in a disposable Control Panel fixture.
Dismissing the owned errors preserved the font draft and let Control
Panel open Keyboard. The local `more-errors.py` driver records the fixture
and checks. DESKTOP-015 remains open for independent disposition of its
full conversion matrix. Prior results remain historical evidence for their
source and images. No debt records were closed.

The production image, diagnostic image, exact diagnostic patch and run
evidence are under `build/fixup47a-round3/`. `SHA256SUMS` identifies
the images and patch. The diagnostic patch creates temporary witness files
in the guest account and delays successful clipboard replies. Use the
production image for the normal qualification and the ThinkPad.

```sh
r=build/fixup47a-round3
s=build/m46g-fixup/system.img
sha256sum -c "$r/SHA256SUMS"
python3 tools/check_m47a_terminal_paste.py "$r/gultall-review.img" "$s" OUT/paste --accel kvm
python3 tools/check_m47a_terminal_paste.py "$r/terminal-delay.img" "$s" OUT/delayed --accel kvm --delayed
python3 tools/check_m47a_input.py "$r/gultall-review.img" "$s" OUT/input --accel kvm
python3 tools/check_m47a_errors.py "$r/gultall-review.img" "$s" OUT/errors --accel kvm
python3 tools/qualify_m47a.py "$r/gultall-review.img" OUT/forms --accel kvm
python3 tools/qualify_m47a_crash.py "$r/gultall-review.img" OUT/crash --accel kvm
```

## Fourth corrective submission

R47A-10 originated in the shared input applet. Readable invalid preferences
went to its status line on open and again after a successful save that the
compositor could not activate. Both paths now use the existing owned error
dialog with repair instructions. Apply and OK retain the parent and saved
value when activation is blocked. The affected applet still stages repair
of its own invalid keys. Successful Apply retains the normal status message.
The existing window continuation drops its state borrow before opening the
dialog. Preference validation, the compositor's policy publication,
and the kernel and SDK syscall contracts retain their existing semantics.

The production KVM regression exercised a 900 percent pointer speed while
saving a 550 ms Keyboard delay with Apply, and a 25 ms delay while saving
105 percent Mouse speed with OK. In both directions the observer checked
the owned error, the blank inline status area after Escape, the preserved
displayed edit and the saved disk bytes. Repair removed the invalid key.
At 460 ms, holding the same key produced three characters before repair and
one afterward. A 720 ms hold then produced six. An 80-count pointer move
traveled 80 pixels before repair and 84 afterward. The previous production
image failed the regression at the initial Keyboard load error.

For DESKTOP-015, carry forward the earlier independent Image Viewer,
application and settings error observations in `MILESTONE_REVIEW.md`.
This round adds both applet directions and the Resource Monitor process
refresh, disk refresh and denied End Process cases. The separate diagnostic
image injects refresh errors after the first good process snapshot and a
permission failure at the termination call. The guest checks dismissal,
suppression of repeated refresh dialogs during the same failure, usable tab
switching and survival of the selected process. The process-list status
continues to identify the retained snapshot. DESKTOP-015 remains open for
the independent reviewer's disposition of the conversion matrix.

The production image passed the system build, formatting, lint and 291
host policy tests. The build retained the vendor awk grammar warnings.
Installed Terminal and File Manager errors passed. The live native forms
demonstration confirmed the M47a splash and release `0.47.1` in `fetch` and
`/sys/summary`. The packaged version matched `config/version.jsonc`
byte for byte. All guest runs used KVM. The live Lanterns crash regression
resolved thread 61 to `play` at `lanterns.c:28` and thread 63 to
`toggle_light` at `light.c:1`. Editor repair, rebuild and retry passed.
Earlier runs remain evidence for their original images. The fresh image
supersedes the previous Keyboard and Mouse presentation evidence.

The production source correction is `dadad0a2` on `milestone_47a_dev`.
The images, local diagnostic patch and driver, and fingerprints are in
`build/fixup47a-round4/`. The production image SHA-256 is
`c2a4df3c5d5e6bbed85380e8c70e68820a10ccc4b523885140e6a7c7df7b59a6`.

```sh
r=build/fixup47a-round4
i=$r/gultall-review.img
s=build/m46g-fixup/system.img
sha256sum -c "$r/SHA256SUMS"
just fmt test-window-policy
just lint
python3 tools/check_m47a_input_errors.py "$i" "$s" OUT/keyboard --accel kvm
python3 tools/check_m47a_input_errors.py "$i" "$s" OUT/mouse --accel kvm --reverse
python3 tools/check_m47a_errors.py "$i" "$s" OUT/errors --accel kvm
python3 tools/qualify_m47a.py "$i" OUT/forms --accel kvm
python3 tools/qualify_m47a_crash.py "$i" OUT/crash --accel kvm
PYTHONPATH=tools python3 "$r/resource-errors.py" "$r/resource-diagnostic.img" "$s" OUT/resource
```

## Fifth corrective submission

R47A-11 came from treating a malformed personal MIME profile as an
unreadable default for each MIME type. Reset attempted to parse the same
profile before editing it and raised a second error. File Associations now
shows one owned error with repair guidance and keeps the shipped type list
available for browsing. It omits the default detail for those MIME rows and
disables Add Type, Edit Type, Set Default and Reset where they would write
the malformed file. Separate extension exception files retain their own
actions. Open sends recognized files to the chooser when their profile is
malformed. Profile writes reread and conditionally replace the file through
the existing syscall and SDK contracts.

Welcome now skips automatic tip advancement when initial preference setup
fails. One owned alert explains the failure and Escape returns to the
fallback tip. Position writes after successful setup still report write
failures through the existing owned dialog.

The installed KVM regression observed one centered, owned alert and a blank
MIME default detail after Escape. Clicking the four disabled actions left
the parent usable. The guest reset the separate `.bmp` exception and the
malformed profile matched its original bytes. In a valid profile, resetting
the Bitmap default wrote the inheritance marker and preserved the unrelated
Plain Text override. Welcome returned to the fallback tip after one Escape
and preserved the malformed preferences. A valid tip position advanced
from zero to one. The test exercised this successful write and the fallback
path. The late write error branch was checked in source.

The prior production image failed the same regression at the first inline
detail check. The passing and negative runs are in `profiles3` and
`baseline3` under the evidence directory. Earlier attempts exposed pointer
pixels in the sampled region and a guest input queue overflow while typing
a fixture command. The final driver moves the pointer clear and paces the
fixture input.

The production image in `build/fixup47a-round5/` was built from the code in
`b80a5c0f` and has SHA-256
`fd8ce6efd82249e45184626240af50e44928c37d182ead95b259b5db099714c7`.
The packaged version configuration matched the source byte for byte. The
live splash showed Build M47a (2026.12.26), and `fetch` and `/sys/summary`
reported `0.47.1`. Formatting, lint and 416 host tests passed. Production
build output retained the vendor awk grammar warnings. Both crash cases
passed in KVM. Thread 61 resolved to `play` at `lanterns.c:28` and thread 63
to `toggle_light` at `light.c:1`. The deliberate game fault was repaired in
Editor, rebuilt and retried successfully. The native forms demonstration
passed, including the resized Greeting, default About, Lanterns win,
Controls submenu selection and the opt-out application menu.

DESKTOP-015 remains open for independent disposition. This round supersedes
the earlier File Associations and Welcome presentation observations. The
other applets' prior evidence remains in the review record.

```sh
r=build/fixup47a-round5
i=$r/gultall-review.img
s=build/m46g-fixup/system.img
sha256sum -c "$r/SHA256SUMS"
just fmt test-window-policy test-file-manager test-settings
just lint
python3 tools/check_m47a_profiles.py "$i" "$s" OUT/profiles --accel kvm
python3 tools/qualify_m47a.py "$i" OUT/forms --accel kvm
python3 tools/qualify_m47a_crash.py "$i" OUT/crash --accel kvm
```

The production build used `python3 tools/gultall.py build --system
--system-image "$i"`. Use a new output path when rebuilding so the reviewed
image and fingerprint remain available.

## Sixth corrective submission

R47A-12 came from rendering `Preference::Unreadable` as a persistent
detail label. Selection now queues the shared owned error for an unreadable
individual MIME default or extension exception. The dialog explains how to
use Reset, and dismissal keeps the selected entry and its controls available.
The alert is consumed once and rereading the same unreadable row leaves it
dismissed.

The installed KVM regression passed for both the initial Bitmap selection
and keyboard navigation to the `.bmp` exception. The captured dialogs were
centered over File Associations. After Escape and another Home or End key,
the selected row remained highlighted and the default detail stayed blank.
Both malformed files retained their bytes through dismissal. Reset wrote
`null` for `image/bmp` in the combined profile and removed the extension
exception file. The earlier combined profile and Welcome cases also passed.
On the previously reviewed image, the same regression timed out waiting for
the initial owned error. The baseline capture shows the inline error.

The production image in `build/fixup47a-round6/` uses the runtime from
`535d0670` and has SHA-256
`12a6f72d52007797a619e176516463fe1fdb44f85bb210a77600a7b23ee590d8`.
The packaged version configuration matched the source byte for byte and
the splash displayed Build M47a (2026.12.26). Formatting, Clippy, and the
window-policy, File Manager, and settings host suites passed. The build and
lint output include the existing vendor awk grammar warnings.

In the live KVM guest, `fetch` and `/sys/summary` reported `0.47.1`.
The native forms demonstration passed. The captures show keyboard input in
Greeting, its anchored resize and default About, a Lanterns win, and the
controls sample with the toolkit About entry disabled.
The two crash checks passed. Thread 61 resolved to `play` at
`lanterns.c:28`. Thread 63 resolved to `toggle_light` at `light.c:1`
in the shared object. The guest Editor repair, rebuild and Space retry passed.

The new KVM captures supersede the individual default and combined profile
qualification for the previous image. The change uses the window's existing
modal state and preference write path. DESKTOP-015 awaits independent
disposition.

```sh
r=build/fixup47a-round6
i=$r/gultall-review.img
s=build/m46g-fixup/system.img
(cd "$r" && sha256sum -c SHA256SUMS)
just fmt test-window-policy test-file-manager test-settings
just lint
python3 tools/check_m47a_profiles.py "$i" "$s" OUT/profiles --accel kvm
python3 tools/qualify_m47a.py "$i" OUT/forms --accel kvm
python3 tools/qualify_m47a_crash.py "$i" OUT/crash --accel kvm
```

<a id="pending-thinkpad-demonstration"></a>

### ThinkPad demonstration for the crash dialog follow-up

Use `build/gultall-system.img` from the follow-up branch. Both this
image and the accepted M47a release identify as 0.47.1.
Follow the [ThinkPad live USB preparation](M30a-INSTALLER-TEST.md#prepare-the-live-usb)
with this image, then boot **Gultall** from the F12 UEFI boot menu.
Use the live desktop and verify the splash and `fetch` before opening
Terminal. In the guest, create and build the deliberate fault.

```sh
cd ~
sed 's/toggle(index - 1);/__builtin_trap();/' /usr/share/examples/lanterns.c > lanterns.c
clang -g -O0 lanterns.c /lib/libgultall_ui.so.1 -o lanterns
./lanterns
```

1. Press **Space** on the focused Lanterns board. Check that the
   Application error notice names `lanterns`. Choose **More details**.
   Record the invalid instruction, the faulting thread, `play` and
   `lanterns.c:28`. Verify that the fixed-width register table has
   aligned columns, including RSP, RIP and RFLAGS. Press **End** to
   inspect the executable identity. Press **Home** to return to the
   fault. Choose **Fewer details**, then **Close**. Confirm
   `crash-report ./lanterns` reports the same thread and location without
   an Administrator prompt. Compare its instruction address with RIP.
2. Open `lanterns.c` in Editor. At line 28 replace `__builtin_trap();`
   with `toggle(index - 1);` and save.
3. Repeat the `clang` and `./lanterns` commands. Press **Space** again,
   verify that the board changes, and close Lanterns normally. Keep the
   report and the repair and retry observations for independent review.

The accepted M47a command-line workflow passed on the ThinkPad.
The new dialog still needs a physical check.
