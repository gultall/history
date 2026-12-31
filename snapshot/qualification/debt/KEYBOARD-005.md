# KEYBOARD-005 — ThinkPad built-in keyboard intermittently fails at boot

**Closed at M36a acceptance.** Founder reported that the ThinkPad P16 Gen 2
sometimes reaches the live USB desktop without a working built-in keyboard.
On those boots the splash omits the Esc invitation and the I²C trackpad
remains usable. This occurs during the boot probe, before the runtime
input path covered by [KEYBOARD-002](KEYBOARD-002.md).

## Observed failure

The founder reproduced the failure on the first attempt with each of two
diagnostic live images. Both logs showed firmware discovery as
`Some(LenovoN3t155)` and an IRQ 1 route. The second identified the failed
exchange at 2.071338 s as
`I8042 initialization failed: Timeout step=select scan set 2 parameter (0x02) status=0x04`.
The driver had accepted ACKs for disabling scanning and starting scan-set
selection. The controller status snapshot had both buffer-full bits clear.
The exact cause of the missing completion remains open. The probe failure
kept the keyboard and the subsequent i8042 AUX TrackPoint setup offline.

## Correction and validation

The production correction is in `ca35d1df`.
Program scan set 2 with controller translation disabled, then enable
translation in the existing activation configuration write, before enabling
scanning and unmasking IRQ delivery. This ordering preserves the translated
format expected by the runtime decoder and the existing wait and retry
policy. The diagnostic build that exercised this ordering also had
failure logging and a temporary live USB login action for collecting
`dmesg`. Production qualification uses the ordinary images and boot path.

The founder reports five successful ThinkPad boots with the diagnostic
candidate. The supplied successful log shows the probe completing at
0.371836 s, then `/dev/relmouse-trackpoint` and `/dev/keyboard-i8042`
registering at about 1.70 s and the graphical desktop becoming ready.
These observations apply to the diagnostic build.
[ThinkPad captures](../evidence/m36a-keyboard/thinkpad-diagnostic-excerpts.txt)

Independently verify the production correction on the designated ThinkPad
across repeated starts. Check that the Esc invitation appears, that Esc can
reveal the transcript, and that built-in keyboard input and the TrackPoint
work after desktop handoff. Record any recurrence with its boot type and
kernel log. The independent reviewer owns issue disposition.

[M36a debt gate](../../milestones/36/36a.md) · [Driver](../../kernel/src/i8042.rs) · [Boot contract](../../docs/M14-IMPLEMENTATION.md#keyboard-and-interrupts)

## Independent corrective review at efb0246f

**Open. Production recurrence blocks M36a.** The founder initially reported five working starts including the Esc invitation, then reproduced the failure with the invitation missing and the built-in keyboard unusable on the production build. No production boot log was available. Boot type, TrackPoint state on the failing start and the exact failed initialization step are unknown. Independent PS/2-only and mixed-input KVM tests passed. The physical closure conditions above remain outstanding. [Corrective review](../../MILESTONE_REVIEW.md)

### Subsequent instrumented ThinkPad failure

The founder supplied these two lines from a failed physical boot:

```text
[    2.072765] I8042 boot exchange timed out: byte=0x02 waiting_for=keyboard-ack writes=1
[    2.072788] I8042 initialization failed: Timeout step=select scan set 2 parameter (0x02) status=0x04
```

The probe had accepted ACKs for F5 and F0. The host wrote the set-2 argument to port 0x60 once and exhausted its reply poll without recognizing a keyboard ACK or a resend request. The later status snapshot shows both controller buffers empty at that instant. The excerpt establishes neither the bytes on the device wire nor the reason the expected reply was unavailable. Image hash and boot type were not supplied. The earlier physical recovery trace identified the same byte and missing ACK. [M32a trace](KEYBOARD-002.md#thinkpad-result-on-2026-11-25)

For a controlled comparison on this model, omit the entire F0/02 negotiation while retaining scan disable, translation before activation and acknowledged scan enable. Verify ordinary and extended key presses and releases as well as the physical closure conditions above.

## Default-set-2 test candidate

The founder requested the Linux translated-port scan-set policy. After an
acknowledged F5, the boot probe now uses default set 2 and omits both F0 and
its parameter. The runtime decoder still requires translated input. Controller
translation is enabled before F4, and activation still requires its ACK.
The probe success message contains `I8042 initialized default-set2`.
[Driver contract](../../docs/M14-IMPLEMENTATION.md#keyboard-and-interrupts)

On the P16 Gen 2, repeat cold starts and restarts. Check the Esc invitation,
open the transcript, type uppercase then lowercase, use the arrows to edit,
and move the pointer with the TrackPoint. Record the boot type and capture
for any recurrence. KEYBOARD-005 remains open pending physical verification.

The founder subsequently reported several working boots with the default-set-2
image and requested a return to the normal image for fixups. No recurrence
was reported in that series. The report did not distinguish cold starts from
restarts or enumerate the transcript, desktop typing and TrackPoint checks.

The later M36a secure-attention correction retains the default-set-2 driver
and re-exercises PS/2 startup on its production image. KVM registered the
keyboard, showed the Esc invitation, opened the transcript and accepted
typed sign-in. QEMU reported the TrackPoint probe as unsupported. The
physical closure conditions remain with the independent reviewer.
[Production regression](../evidence/m36a-secure-attention/README.md)

## Final candidate review at 22e6e6bb

The founder confirmed keyboard-enabled boots across multiple starts of the corrected production candidate, including pressing Esc. The founder subsequently confirmed desktop typing with Shift, uppercase and lowercase input, Esc use and working TrackPoint movement. The founder confirmed that Esc at the splash displayed the boot transcript, arrow keys moved the editing cursor, and the successful starts included both cold power-ons and warm restarts. Independent host-KVM PS/2 and mixed-input regressions passed. The reviewer verified the physical gate and closed KEYBOARD-005. [Final review](../../MILESTONE_REVIEW.md)
