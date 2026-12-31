# M34b guest scanout

The captures come from the production M34b image running in QEMU 11.1.3
with KVM, four vCPUs, 1 GiB of RAM and an 800×600 desktop. The test used
a disposable copy with an M33 data partition enrolled by the Bitblast
fixture. The production code is in local commit `33f4219`.

- [First Alt+Tab](first-alt-tab.png) shows `M34a-plan.txt — Editor` selected
  in the overlay while `notes.txt — Editor` remains active on the taskbar.
  Both Editors show their own document preview. Terminal is the third card.
- [Minimized Terminal highlighted](minimized-terminal-highlighted.png) shows
  its retained preview while the taskbar still marks Terminal minimized
  and the plan Editor active.
- [Terminal restored](terminal-restored.png) shows the result of releasing
  Alt while that task is selected.
- [Installed splash](installed-splash.png) shows **Milestone 34b**. The
  packaged `/etc/version.jsonc` matched the tracked configuration byte for
  byte.

The production image `build/m34b-review.img` has SHA-256
`f17a180bc1b1b9a38e229d6bf0effe022b75ae45b70bca16fd5d0fb83927b6d8`.
The enrolled fixture `build/fix33-fresh-a/split/other.img` has SHA-256
`b3f323be8db23872fc081b66889d496f01b575746d40a89b3f173afc0d587846`.
Guest serial logs and original PPM captures are under
`build/m34b-review-guest/switcher/`.

```sh
just --tempdir /tmp qualify-m34b build/m34b-review.img build/fix33-fresh-a/split/other.img build/m34b-review-guest --accel kvm
```

The driver exited successfully after the splash, launch, title and artwork
checks, forward and reverse cycling, activation on Alt release, two rapid
toggles, Escape cancellation, leaving a cycled-past Terminal minimized,
restoring Terminal when selected, opening Menu with Super and typing a command
in the restored Terminal.
