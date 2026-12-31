# M34d R34D-03 qualification

Source tested at `c27f79f5b04977f38271737c846af303de8cd758`. The earlier
[corrective qualification](../m34d-corrected/README.md) remains evidence for its
tested revision. Its unlock power assertion exercised call 47, whose
bootstrap-init check denies either greeter, so it did not establish the
unlock greeter's denial through call 54.

Host Linux 7.3.4-300.fc45.x86_64 and QEMU 11.1.3 ran guests with host KVM,
four vCPUs, 1 GiB RAM, and 800×600 scanout. The sandbox hid `/dev/kvm`.
The host device read/write check and escalated guest commands succeeded.
Each run used a disposable disk. Both production-layout builds passed
their filesystem checks. The packaged version matched `config/version.jsonc`
byte for byte, and the installed qualifier verified the **Milestone 34d**
splash glyphs in both builds.

| Input image | SHA-256 |
| --- | --- |
| `build/m34d-r34d03-production.img` | `0615b58ebc4e67b27623b22859b55594ce5009a8cb0b0cf3aad2ffe7582f722c` |
| `build/m34d-r34d03-confinement.img` | `7a9b3c34538d7e3b487b2b5ac23a15e82902babc21fdfcc26e96cb841fffd373` |
| `build/fix33-fresh-a/split/other.img`, enrolled fixture | `b3f323be8db23872fc081b66889d496f01b575746d40a89b3f173afc0d587846` |
| `build/m34d-handoff-confinement.img`, stale probe | `d605729705a5ddc93a383d7a57afbdcc852ce7947bd0e719d2fdbe3df7abec58` |

| Packaged artifact | Production SHA-256 | Confinement SHA-256 |
| --- | --- | --- |
| EFI `/ponderosa` | `f9eb489cae6c8319cf4fc143cbf666b341b0320f20a962f1479aeb6590a9ddcc` | `9ce906a815b04b329c14977286d8396121606f709c9b4d2b97871d11898ef98b` |
| `/bin/init` | `f7bd5c54c7c5c709462dd18f486cb751fac875f3811edbd6bc4333451704e88e` | same |
| `/bin/greeter` | `481ac0fafc9a66513f6d21827cfe32de7cbf2f4d8ec71ebfef2474700fc76d62` | `d0459c0b7699cf0ad30fc718b520802be954a75e7b13394ae306f2e8e73398ee` |
| `/bin/compositor` | `3a7effc22362911f4ea6c6d9959f4311f9d554d657db0838167d728e693e4f77` | same |
| `/etc/version.jsonc` | `65dab6ca0739c1feeeba97b6b8512954dc9dcd0a9c0e07b9e59714276231845c` | same |

Both builds used `python3 tools/ponderosa.py build --system --system-image IMAGE`.
The confinement build set `PONDEROSA_M34D_CONFINEMENT_TEST=1`. The installed
guest command was `just --tempdir /tmp qualify-m34d SYSTEM ENROLLED OUTPUT
--accel kvm`, with `--confinement` for the corrected and stale probe images.

- Both corrected images passed cancellation, rejection of another account,
  owner unlock, retained Editor bytes, a background write during the lock,
  held-input handback, logout, desktop Restart and desktop Shutdown.
  [Production lock serial](production-lock-serial.log.gz) ·
  [Production power serial](desktop-power-serial.log.gz) ·
  [Instrumented power serial](confinement-power-serial.log.gz)
- Each instrumented unlock greeter checked its principal, tested spawn,
  storage and directory confinement, and received EACCES from call 54
  operation 1 for Shutdown while its owner was signed in. Init recorded the
  specific result before each lock-ready event. Both helpers then completed
  owner unlock. [Instrumented lock serial](confinement-lock-serial.log.gz)
- The stale probe produced its original pass marker and reached lock-screen
  readiness. The new validator failed at the first lock because that marker
  supplies no call 54 result. The prior validator accepted this image in
  both lock cycles. [Guest serial](stale-serial.log.gz) ·
  [Validator failure](stale-validator.log.gz) ·
  [Prior results](../m34d-corrected/README.md)
- The installed pre-login greeter restarted and shut down the guest. The
  same existing regression driver, `env PYTHONPATH=tools python3
  build/m34d-fixup-extra.py SYSTEM ENROLLED OUTPUT`, also confirmed that three
  consecutive failed helpers retired the concealed desktop.
  [Pre-login power serial](prelogin-power-serial.log.gz) ·
  [Failed-helper serial](failed-helper-serial.log.gz)

Formatting, configured Clippy, a separate Clippy compile of the instrumented
greeter, Python byte compilation, whitespace checks and all four greeter-input
tests passed. Source for the kernel routing and local-power eligibility checks
was unchanged in this correction. The focused seat regression and M34b
switcher evidence remain in the earlier record. The ThinkPad was unavailable.
M34d adopted the keyboard trigger. Physical ACPI short-press delivery remains
an M53 gate under [ACPI-002](../../debt/ACPI-002.md).
