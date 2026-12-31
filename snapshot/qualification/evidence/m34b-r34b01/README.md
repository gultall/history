# M34b recovery correction evidence

The corrected builds use source commit
`e4dde5cb241c0cd7d27e4d158b71da81b129f8bc`. The baseline is the independent
review build for `57d0c60`, whose image digest matches the review record.
Both builds use the same Bitblast-enrolled M33 fixture. The redirected
driver logs and guest serial streams are retained here with the production
scanout captures.

QEMU 11.1.3 ran under KVM with four vCPUs, 1 GiB RAM and an 800×600 desktop.
The sandbox device check failed, the escalated host `/dev/kvm` check passed,
and the guest checks ran with escalation. Physical hardware was unavailable.

| Image | Recovery during visible switcher | Recovery after cancellation with Alt held |
| --- | --- | --- |
| Reviewed production | Overlay and focus preconditions passed. Timed out waiting for the keyboard-exit marker. | Right Alt opened the overlay. Plain Escape closed it and preserved Editor focus. The right Ctrl+Escape press timed out waiting for the keyboard-exit marker. |
| Corrected production | Keyboard-exit marker and init's clean compositor exit observed. | Keyboard-exit marker and init's clean compositor exit observed. |
| Corrected damage verification | Keyboard-exit marker and init's clean compositor exit observed. | Keyboard-exit marker and init's clean compositor exit observed. |

The corrected runs also passed the milestone scenario. The [first Tab](first-alt-tab.png)
highlighted the plan while notes remained active. Cycling, rapid toggling,
plain Escape, and a Tab and release after cancellation preserved the expected
focus. The [minimized selection](minimized-terminal-highlighted.png) kept its
preview, and releasing on it [restored Terminal](terminal-restored.png).
Menu and restored Terminal input worked. The [installed splash](installed-splash.png)
displayed **Milestone 34b**. The extracted `/etc/version.jsonc` matched the
tracked configuration and the packaged production compositor matched the
rebuilt ELF byte for byte. The recovery preconditions are visible in the
[open](switcher-before-recovery.png) and [cancelled](cancelled-before-recovery.png)
captures. Exit is recorded in the serial logs.

From the repository root, build and qualify with fresh output directories.

```sh
python3 tools/ponderosa.py build --system --system-image build/m34b-r34b01.img
just --tempdir /tmp qualify-m34b build/m34b-r34b01.img build/fix33-fresh-a/split/other.img build/m34b-r34b01-guest --accel kvm
PONDEROSA_M19D_VERIFY_DAMAGE=1 python3 tools/ponderosa.py build --system --system-image build/m34b-r34b01-damage.img
just --tempdir /tmp qualify-m34b build/m34b-r34b01-damage.img build/fix33-fresh-a/split/other.img build/m34b-r34b01-damage-guest --accel kvm
```

For the baseline, the same driver ran with `build/independent34b.img` and
`build/m34b-r34b01-red-active`. Its first recovery check failed as expected.
The cancelled case ran separately using the driver's existing boot fixture
and `recover_after_cancellation` on the reviewed image.

- [Build, fixture and source fingerprints](artifact-sha256.txt)
- [Archived evidence fingerprints](evidence-sha256.txt)
- [Prior implementation evidence](../m34b/README.md)
