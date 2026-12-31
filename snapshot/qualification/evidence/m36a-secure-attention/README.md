# M36a secure attention and production requalification

The final production build and primary qualification used
`663a0c4c6f12634131af173402b1ebf32cf1ee9d`. The earlier corrected image for
the supplemental lock and cross-login tests used
`ab1cd57e73633cdb0776f2e5e715e969c7d89a83`. The follow-up routes two
test fixtures through the production attachment method. The flat compositor
binary and the packaged init and desktop-shell executables match across the
two builds. The images and ELF containers have separate fingerprints.
Linux `7.3.4-300.fc45.x86_64`, QEMU `11.1.3` and Rust `1.99.0`.
The sandbox hid `/dev/kvm`. The escalated read/write check passed and
each guest in this record ran on host KVM. The installed desktop used four
vCPUs, 1 GiB RAM and 800×600 scanout. Each run used a disposable disk.
[Source and media fingerprints](fingerprints.txt)

| Executed check | Result |
|---|---|
| `just test-window-policy` | The two new tests failed on the original dispatcher and retirement behavior, with the other 33 compositor tests passing. After correction, 35 compositor and 12 shell tests passed. The tests independently control which side of retirement receives Ctrl+Alt+Del. They check modal capture, discard of detached input and fresh delivery to the replacement. |
| `just fmt`, `just --tempdir /tmp lint`, `PYTHONPATH=tools python3 -m unittest tools/test_qualify_m36a.py`, `git diff --check master...HEAD` | Passed, including the complete configured Clippy matrix and both role-denial marker tests. |
| `SOURCE_DATE_EPOCH=1795737600 python3 tools/ponderosa.py build --system --system-image build/ponderosa-m36a-corrected.img` | Passed, including ext4 checks. The source and extracted `/etc/version.jsonc` matched. Direct inspection read **Build M36a (2026.11.27)**. [Capture](version.png) |
| `just --tempdir /tmp qualify-m36a build/ponderosa-m36a-default-set2.img ENROLLED build/m36a-sas-before --accel kvm` | Expected failure. The first shell retired and a replacement started. Desktop pixels returned and the Security matcher timed out. [Serial](prior-image.log.gz) · [Capture](prior-image-after-restart.png) |
| `just --tempdir /tmp qualify-m36a build/ponderosa-m36a-corrected.img ENROLLED build/m36a-final-qualified --accel kvm` | Passed. Compositor PID 21 retained the client windows across retired shell PIDs 23 and 50. Security appeared after each replacement and pointer cancellation restored the desktop. Editor retained its unsaved bytes, accepted added text and saved the combined contents. Task icons, restore and maximize, launcher-key search, Quick Launch order and removal, role denial, logout, reboot and shutdown passed. [Serial](desktop.log.gz) · [Open dialog restart](security-after-open-dialog-restart.png) · [Adjacent chords](security-after-adjacent-chords.png) · [Rebuilt tasks](tasks-after-cancel.png) |
| `PYTHONPATH=tools python3 /tmp/m36a-final-ps2.py` | M35's `details-ps2` scenario with the M36a version expectation and final production image. Two vCPUs and 1920×1080 firmware scanout. Passed from the first visible Esc invitation through a single Esc press and typed login to the desktop. The kernel logged `I8042 initialized default-set2`. [Serial](ps2.log.gz) · [Invitation](ps2-invitation.png) |
| `PYTHONPATH=tools python3 /tmp/m36a-sas-lock.py` | M34d's desktop scenario with the M36a version expectation. Passed password rejection, owner unlock, retained Editor bytes, background progress, held-input recovery, cancellation and logout. [Serial](lock.log.gz) |
| `PYTHONPATH=tools python3 /tmp/m36a-sas-prior.py` | Repeated the earlier cross-login driver on the corrected image. Alice's delayed job recorded its start. After logout the later write and reboot did not occur. The next account launched and focused Editor. [Serial](previous-session.log.gz) |

`ENROLLED` was the two-account native-ACL image pinned in the fingerprints.
The PS/2 and lock drivers adapted the existing scenario oracles to the
M36a version. The cross-login driver changed only its input image and
output directory. The adjacent-chord guest run does not locate the exact
retirement boundary. The policy tests cover both orderings directly.

This record replaces prior production evidence for modal input during shell
replacement. The earlier physical observations and the mixed-keyboard
regression remain associated with their original images. The designated
ThinkPad's repeated production boot, keyboard, and TrackPoint checks are
still due. [KEYBOARD-005](../../debt/KEYBOARD-005.md)
