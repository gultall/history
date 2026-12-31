# M34d corrective qualification

Source tested through `061eede16ed223abc37bbd1bb3d04da33c272f06`.
Linux 7.3.3-300.fc45.x86_64 and QEMU 11.1.3 used host KVM. Installed guests
used four vCPUs, 1 GiB RAM and 800×600 scanout. Each installed run assembled
a disposable disk with the enrolled M33 account fixture.

| Artifact | SHA-256 |
| --- | --- |
| `build/m34d-handoff-production.img` | `293f5c2468b23e0c527ece254bba5878244f1fee9d85d13ae7fb39f2f35f2f14` |
| `build/m34d-handoff-confinement.img` | `d605729705a5ddc93a383d7a57afbdcc852ce7947bd0e719d2fdbe3df7abec58` |
| `build/fix33-fresh-a/split/other.img` | `b3f323be8db23872fc081b66889d496f01b575746d40a89b3f173afc0d587846` |
| `build/ponderosa.img` from the focused seat run | `dd881bc2c82b6be9ac9c438e0600d1f626976645cfb588c6d5900c0a38e773b5` |

| Installed ELF | SHA-256 |
| --- | --- |
| `/bin/init` in both system images | `9f05f336d9274f25c0d346a968ce7e942bbee7ca7bf2118e06cc88160d4f1024` |
| `/bin/compositor` in both system images | `3a7effc22362911f4ea6c6d9959f4311f9d554d657db0838167d728e693e4f77` |
| `/bin/greeter` in production | `374663552901551688faa557cbfbaa04ffd711cd082ec9f5ee573cff155760f8` |
| `/bin/greeter` with the probe | `10455f6d9db75187e333203072f7209d8a8c6e3bccda16743a62188e1802cb64` |

The production-layout builds used `python3 tools/ponderosa.py build --system
--system-image IMAGE`. The confinement build set
`PONDEROSA_M34D_CONFINEMENT_TEST=1`. The [implementation document](../../../docs/M34d-IMPLEMENTATION.md#qualification)
gives the guest and focused seat commands.

- Production QEMU verified the **Milestone 34d** splash glyphs, Ponderosa
  Security, both cancel paths, two lock cycles, rejection of another
  account's valid password, owner unlock, Editor contents and background job
  progress. On the second unlock the test held Shift and a pointer button
  across the handoff. The Editor remained active and native file readback
  matched the original text followed by lowercase `z`. Logout returned to
  sign-in. Restart rebooted and Shutdown reached guest-off.
  [Version](version.png) · [Locked](lock-screen.png) · [Restored Editor](same-editor-after-unlock.png) ·
  [Lock serial](lock-serial.log.gz) · [Power serial](power-serial.log.gz)
- Each of the two instrumented helpers reported confinement after checking
  account and session identity and observing EACCES for spawn, write-open,
  create, power and session IPC lookup. A read-only open of the same fixture
  file succeeded. The validator rejected the production image when asked for
  this probe result.
  [Probe serial](confinement-serial.log.gz) · [Negative result](unprobed-image-rejected.log.gz)
- `python3 tools/qualify_m12d.py --mode lock-routing --cpus 4 --ram 512`
  verified that the suspended reader's READ and SYNC returned EACCES and
  that report publication appended only to the helper's queue. Resume
  retained physical key state, required synchronization, and started with
  an empty queue. The broader native seat probe encountered its older
  manager-grant assertion after the seat routing proof during fixture repair.
  [Focused seat serial](seat-serial.log.gz) · [Broader fixture failure](legacy-seat-probe-failure.log.gz)
- Removing the greeter font on a disposable live root caused three startup
  failures. The desktop remained concealed through teardown. The installed
  sign-in greeter could still restart and shut down in a separate guest.
  The M34b switcher checks covered previews, focus, cycling, cancellation
  and both keyboard recovery cases.
  [Retirement serial](failed-helper-serial.log.gz) · [Sign-in power serial](sign-in-power-serial.log.gz) ·
  [Switcher serial](switcher-serial.log.gz)
