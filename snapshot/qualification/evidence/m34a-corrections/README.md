# M34a launcher corrective qualification

The tested source was clean at `8c006c5b0f94e51ae297c0a52b371f8017b65b77`.
The last production change was `1b05bf1`. Linux ran QEMU 11.1.3 with KVM,
four vCPUs, 1 GiB of guest RAM and an 800 × 600 desktop. The sandbox
`/dev/kvm` check failed. The escalated read/write check and KVM guest runs
succeeded. The tests used disposable media. [Tested source](tested-source.txt)

## Commands and results

| Command | Observed result |
| --- | --- |
| `python3 tools/ponderosa.py build --system --system-image build/fix34a-final/system.img` | Exit 0. Image build and filesystem checks passed. [Build log](system-build.log) |
| `just --tempdir /tmp fmt` and `just --tempdir /tmp lint` | Exit 0 for both. [Formatting](fmt.log.gz) · [Configured lint checks](lint.log.gz) |
| `just --tempdir /tmp test-window-policy` | 36 passed. [Host window tests](window-policy.log.gz) |
| `just --tempdir /tmp test-settings` | 6 passed. [Settings tests](settings.log.gz) |
| `cargo test -p ponderosa-core ps2::tests --lib` | 3 passed. [PS/2 decoder tests](ps2.log.gz) |
| `python3 -m unittest discover -s tools -p test_command_metadata.py` | 14 passed. [Command metadata tests](metadata.log.gz) |
| `python3 -m py_compile tools/qualify_m34a.py` and `git diff --check 8c0703e..HEAD` | Exit 0 for both. |
| `just --tempdir /tmp qualify-m34a build/fix34a-final/system.img build/fix33-fresh-a/split/other.img build/fix34a-final/guest --terminal build/fix34a-final/terminal.elf --accel kvm` | Exit 0 for the live, installed and corrective phases. [Driver log](guest.log) · [Live serial](live-serial.log.gz) · [Installed serial](installed-serial.log.gz) · [Corrective serial](corrective-serial.log.gz) |
| `just --tempdir /tmp qualify-m34a build/independent34a.img build/fix33-fresh-a/split/other.img build/fix34a-final/reviewed-negative --terminal build/fix34a/terminal.elf --accel kvm --corrections-only` | Expected exit 1 at the seven-task check. The reviewed image showed two Editor tasks and a red Menu control after one paced click and six rapid clicks. The corrected image showed seven tasks and the ordinary Menu control. [Negative driver log](reviewed-negative.log) · [Reviewed scanout](reviewed-rapid-editor-clicks.png) · [Corrected scanout](seven-editor-tasks.png) |

The release image SHA-256 is
`90244ca6d6d20e3e3d5cb7268c4e57ede8590b09a9cbcd4191d754d28255d418`.
The SHA-256 manifest pins the full image, EFI kernel, packaged compositor,
packaged Terminal, packaged version, reviewed image, enrolled input disk
and exact validator. The compositor and Terminal extracted from the release
root matched the build outputs, and the extracted version matched
`config/version.jsonc`. Both guest glyph checks saw **Milestone 34a**.
[Fingerprints](fingerprints.sha256) · [Live splash](live-version.png) · [Installed splash](installed-version.png)

## Observable corrections

- Programs opened on pointer motion, and the pointer reached a selectable
  app row. A scrolled list reopened with the first entry selected and
  visible, and Enter launched Amber Demo. [Pointer crossing](pointer-enters-cascade.png) · [Keyboard re-entry](programs-reentered-first-selected.png)
- With a focused Terminal, neither order of the pointer/Super chord opened
  Menu. The installed run also checked standalone Super, dismissal and
  restored Terminal input. The live and installed phases demonstrated
  registration discovery and removal, icon precedence and fallback, pin
  persistence, account isolation, and task switching. [Pointer first](pointer-first-super-chord.png) · [Super first](super-first-pointer-chord.png) · [Live icons](live-programs.png)
- A real spawn failure for Broken Launch displayed **Permission denied**,
  while Menu retained its ordinary control. The notice expired with Menu
  open. [Failure](named-launch-failure.png) · [Expired notice](launch-failure-expired.png)
- A fresh sign-in with an ELOOP shortcut preference could browse Programs,
  find and launch Terminal, and received a **Symbolic link loop** notice
  when saving a shortcut. The validator compared the symlink's ext4 stat
  before and after the attempted save. [Programs](programs-with-preference-loop.png) · [Shortcut failure](pin-failure-with-menu-usable.png) · [Terminal](terminal-launched-with-preference-loop.png)

The reviewed image's launcher and input results document the previous
candidate. The corrected run supplies evidence for those paths on the
updated compositor. On-guest allocation exhaustion during queue admission
and a physical run of the corrected image were unavailable. The earlier
ThinkPad confirmation for the reviewed image remains in the independent
record. [Independent review](../../../MILESTONE_REVIEW.md)
