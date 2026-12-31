# M34a search selection and shortcut removal qualification

The production build used the clean tree at
`8d2808756fc72c9b9035351b5d64becbe113e6f5`. QEMU 11.1.3 ran on
Linux 7.3.3 with host KVM, four vCPUs, 1 GiB of guest RAM and an 800 × 600
desktop. The sandbox could not access `/dev/kvm`. The escalated host
read/write check succeeded. All guest disks were disposable.
[Tested source commit and tree](tested-source.txt)

## Commands and results

| Command | Observed result |
| --- | --- |
| `python3 tools/ponderosa.py build --system --system-image build/fix34a-intent-final/system.img` | Exit 0, including filesystem checks. [Production build log](system-build.log) |
| `just --tempdir /tmp fmt` and `just --tempdir /tmp lint` | Both exited 0, including configured Clippy checks. [Format log](fmt.log.gz) · [Lint log](lint.log.gz) |
| `just --tempdir /tmp test-window-policy` and `just --tempdir /tmp test-settings` | 40 window-policy tests and 6 settings tests passed. New host coverage exercised a scrolled keyboard selection, registration reindexing and disappearance, repeated removal admission, and a Menu pin changing from add to remove during a mouse press. [Window policy log](window-policy.log.gz) · [Settings log](settings.log.gz) |
| `cargo test -p ponderosa-core ps2::tests --lib` and `python3 -m unittest discover -s tools -p test_command_metadata.py` | 3 PS/2 tests and 14 command metadata tests passed. [PS/2 log](ps2.log.gz) · [Metadata log](metadata.log.gz) |
| `python3 -m py_compile tools/qualify_m34a.py` and `git diff --check 8c0703e..8d28087` | Both exited 0. |
| `just --tempdir /tmp qualify-m34a build/fix34a-final/system.img build/fix33-fresh-a/split/other.img build/fix34a-intent-negative --accel kvm --shortcut-intent-only` | Expected exit 1. Teal lost its highlight after pinning, Enter opened Amber, and two quick removals left Teal both visible and saved. [Negative driver log](reviewed-negative.log) · [Negative serial log](reviewed-negative-serial.log.gz) |
| `just --tempdir /tmp qualify-m34a build/fix34a-intent-final/system.img build/fix33-fresh-a/split/other.img build/fix34a-intent-final/guest --terminal build/fix34a-intent-final/terminal.elf --accel kvm` | Exit 0 for all four guest phases. [Driver log](guest.log) · [Live serial](live-serial.log.gz) · [Installed serial](installed-serial.log.gz) · [Earlier findings serial](corrective-serial.log.gz) · [Shortcut intent serial](shortcut-intent-serial.log.gz) |

## Guest observations

- Teal was highlighted in the three Demo search results and stayed
  highlighted as Ctrl+Enter added its shortcut. Enter opened Teal.
  [Before pin](teal-selected.png) · [After pin](teal-after-pin.png) · [Teal window](teal-launched.png)
- Two rapid right-button press and release pairs left Teal absent from the
  taskbar. The ext4 readback from Alice's copied data partition contained
  an empty shortcut array. [After both clicks](after-two-removals.png) · [Saved preference](alice-launcher.jsonc)
- The live and installed phases exercised all shipped artwork, three-surface
  icon precedence and fallback, descriptor addition and removal, native
  launch, shortcut persistence and account isolation, window switching, and
  Super and pointer chords. The earlier corrective phase exercised hover,
  scrolled keyboard re-entry, seven rapid launches, named timed failures,
  and a preference symlink loop. [Live Programs](live-programs.png)
- The initial correction at `03eed28` passed live and installed phases but
  failed the preference-loop case because Enter retried a failed pointer
  pin. The follow-up at `8d28087` restores selection to the app row after
  a pin attempt. The final run opened Terminal and preserved the link.
  [Initial run](first-corrective-attempt.log) · [Final Terminal launch](terminal-after-failed-pin.png)

## Build identity and evidence scope

The corrected production image SHA-256 is
`11d3f354790930be87af1d01b28459bbed1180617afe3deb2e62de226df219b1`.
The packaged compositor and Terminal matched their build outputs. The
packaged kernel matched the generated boot ELF and embedded the same
compositor for ramfs boot. The packaged version matched
`config/version.jsonc`. Live and installed scanout confirmed
**Milestone 34a**. All eight entries in the current fingerprint manifest
verified. [Fingerprints](fingerprints.sha256) · [Live splash](live-version.png) · [Installed splash](installed-version.png)

Earlier launcher, taskbar, and input results apply to their original binaries.
The prior ELF icon placement and stripping checks remain applicable to the
unchanged application sources and packaging rules. The historical correction
manifest's validator entry can be verified from
`git show 8c006c5:tools/qualify_m34a.py`. The current manifest identifies
the extended driver. [Earlier correction evidence](../m34a-corrections/README.md) · [Independent review](../../../MILESTONE_REVIEW.md)

The designated ThinkPad was unavailable. Repeat standalone Super on the
desktop and with Terminal focused, holding and dismissing Menu, both
pointer/Super chord orders, and Programs hover on the corrected image.
The earlier founder confirmation is attributable to its original build.
Guest queue exhaustion was assessed in source and by the existing buffer
growth regression. [DESKTOP-005](../../debt/DESKTOP-005.md)
